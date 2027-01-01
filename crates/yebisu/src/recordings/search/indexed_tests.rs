//! The search, the pages and forgetting on a host that has index files.
use super::{
    tests::{HOUR, NOW, answer, go},
    *,
};
use crate::recordings::{
    pages::{Page, Pages, Turn},
    play::Stage,
    shared::lock,
    store::Store,
    test_support::{
        HOST, Host, Made, Pad, TARGET, end, imported, lines, ok, record, some, text_of, texts_of,
        uid, until,
    },
};
use yebisu_recall::sync::{Action, Called, FileName};

const START: Moment = Moment(NOW.0 - HOUR);

fn texts(found: &Found) -> Vec<String> {
    found.hits.iter().map(|hit| hit.text.to_string()).collect()
}

fn newest_first(lines: &[String]) -> Vec<String> {
    lines.iter().rev().cloned().collect()
}

/// The names of the files that are searched, the newest first.
fn files(recordings: &crate::recordings::Recordings, store: &Store) -> Vec<FileName> {
    let library = &recordings.shared.hunt.library;
    let volumes = library.volumes(&recordings.shared, store);
    volumes.all.iter().map(|one| one.name.clone()).collect()
}

fn segment(number: u8, index: u32) -> FileName {
    FileName::Segment {
        uid: uid(number),
        index,
    }
}

fn turned(pages: &Pages, turn: Turn) -> Arc<Page> {
    let generation = pages.send(turn);
    until("the page is turned", || {
        let page = pages.page();
        page.is_some_and(|page| page.generation == generation)
    });
    some(pages.page())
}

#[test]
fn text_in_an_index_file_is_not_read_out_of_segments_again() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 100);
    let made = record(HOST, uid(1), START, 1000, 20, &words);
    host.add_segments(uid(1), &made);
    // The recorder has not got to the last two of the five segments.
    let id = host.index(&[text_of(&made[..3])], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let store = some(recordings.shared.store());
    let expected = [segment(1, 4), segment(1, 3), FileName::Index { id }];
    assert_eq!(files(&recordings, &store), expected);
    let found = answer(&recordings, "alpha", 1);
    assert_eq!(texts(&found), newest_first(&words));
    assert!(
        found
            .hits
            .iter()
            .all(|hit| hit.replayable && &*hit.name == "terminal 1")
    );
    assert!(!found.more && found.damaged == 0);

    // Then it has, and merges both files.
    let all = host.index(&[text_of(&made)], &[id]);
    recordings.redial();
    until("the merged file is searched", || {
        files(&recordings, &store) == [FileName::Index { id: all }]
    });
    assert_eq!(
        texts(&answer(&recordings, "alpha", 2)),
        newest_first(&words)
    );
}

#[test]
fn every_letter_typed_gives_what_a_new_search_would() {
    let host = Host::new(HOST, NOW);
    let words: Vec<String> = (0..400)
        .map(|n| {
            format!(
                "{} 夜の報告 {n}",
                ["build", "buffer", "bug", "tests"][n % 4]
            )
        })
        .collect();
    let made = record(HOST, uid(1), START, 1000, 100, &words);
    host.add_segments(uid(1), &made);
    for text in texts_of(&made).into_iter().take(3) {
        host.index(&[text], &[]);
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let mut generation = 0;
    for typed in ["buffer夜の報告 39", "tests 夜", "報告31", "bugs"] {
        for (end, letter) in typed.char_indices() {
            let query = &typed[..end + letter.len_utf8()];
            generation += 1;
            let found = answer(&recordings, query, generation);
            let plain = |text: &str| text.replace(' ', "");
            let mut expected = newest_first(&words);
            expected.retain(|line| plain(line).contains(&plain(query)));
            assert_eq!(texts(&found), expected, "{query}");
        }
    }
}

#[test]
fn an_imported_record_is_only_in_an_index_file_and_opens_as_text() {
    let host = Host::new(HOST, NOW);
    let words = lines("same words", 3);
    let made = record(HOST, uid(1), START, 1000, 30, &words);
    host.add_segments(uid(1), &made);
    let import = imported(uid(2), START.plus(300), 1000, &words);
    host.index(&[text_of(&made), import], &[]);
    host.name(Called {
        uid: uid(2),
        origin: Origin::ClaudeRecord,
        name: "夜の記録".to_owned(),
        address: "0a1b".to_owned(),
        program: "claude".to_owned(),
        cwd: "/work".to_owned(),
        from: START,
        to: NOW,
    });
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "same words", 1);
    let named = (&*found.hits[1].name, &*found.hits[1].program);
    assert_eq!(named, ("夜の記録", "claude"));
    let hits: Vec<_> = found
        .hits
        .iter()
        .map(|hit| (hit.uid, hit.replayable, hit.origin, hit.text.to_string()))
        .collect();
    let of = |text: &String| {
        [
            (uid(1), true, Origin::Core, text.clone()),
            (uid(2), false, Origin::ClaudeRecord, text.clone()),
        ]
    };
    let expected: Vec<_> = words.iter().rev().flat_map(of).collect();
    assert_eq!(hits, expected);
    assert_eq!(&*found.hits[1].target, TARGET);

    let player = recordings.player(uid(2));
    let text = Stage::Text(Origin::ClaudeRecord);
    until("it says that it is text", || player.stage() == text);
    let hit = &found.hits[1];
    let pages = recordings.pages(uid(2));
    let quote = Some("WORDS".into());
    let page = turned(
        &pages,
        Turn::Around {
            place: hit.place(),
            quote,
        },
    );
    assert_eq!(page.origin, Origin::ClaudeRecord);
    assert_eq!(page.name, "夜の記録");
    let (line, range) = some(page.mark.clone());
    assert_eq!((line, &page.lines[line].text[range]), (2, "words"));
}

#[test]
fn a_year_of_one_terminal_is_read_in_parts() {
    let host = Host::new(HOST, NOW);
    let words = lines("row", 21_000);
    // Three lines each moment: a part must not end between them.
    let (origin, mut text) = imported(uid(3), START, 1, &words);
    for (number, line) in (0..).zip(&mut text) {
        line.place.at = START.plus(number / 3 * 10);
        line.until = line.place.at;
    }
    let place = text[12_345].place;
    host.index(&[(origin, text)], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let pages = recordings.pages(uid(3));
    let mut page = turned(&pages, Turn::Start);
    let mut read: Vec<String> = Vec::new();
    loop {
        // Pages share a few lines.
        let known = read.len().saturating_sub(20);
        let shared = if read.is_empty() || page.last { 0 } else { 20 };
        if shared > 0 {
            assert_eq!(
                read[known..],
                page.lines[..20]
                    .iter()
                    .map(|line| line.text.to_string())
                    .collect::<Vec<_>>()
            );
        }
        if page.last {
            break;
        }
        read.extend(
            page.lines[shared..]
                .iter()
                .map(|line| line.text.to_string()),
        );
        page = turned(&pages, Turn::After);
    }
    assert_eq!(read, words[..read.len()]);
    assert!(read.len() >= 20_000);
    assert_eq!(some(page.lines.last()).text.as_ref(), "row line 20999");
    let page = turned(&pages, Turn::Around { place, quote: None });
    let (line, _) = some(page.mark.clone());
    assert_eq!(&*page.lines[line].text, "row line 12345");
    assert!(!page.first && !page.last);
}

#[test]
fn an_index_file_that_does_not_read_is_counted_and_fetched_again() {
    let host = Host::new(HOST, NOW);
    let made = record(HOST, uid(1), START, 1000, 50, &lines("alpha", 100));
    // Without segments there is nothing else that has the words.
    host.index(&[text_of(&made)], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(answer(&recordings, "alpha", 1).hits.len(), 100);
    let mut generation = 1;
    for changed in [true, false] {
        end_of(&mut recordings, &pad);
        let name = some(
            pad.folder
                .files()
                .into_keys()
                .find(|name| name.contains("/text/")),
        );
        let path = pad.folder.path().join(name);
        let mut bytes = ok(std::fs::read(&path));
        if changed {
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
        } else {
            bytes.truncate(10);
        }
        ok(std::fs::write(&path, bytes));
        generation += 1;
        let found = answer(&recordings, "alpha", generation);
        assert!(found.damaged == 1 && found.hits.is_empty(), "{changed}");
        go(&mut recordings, &[TARGET]);
        until("it is found again", || {
            generation += 1;
            answer(&recordings, "alpha", generation).hits.len() == 100
        });
    }
}

/// Starts the app again, without a connection yet.
fn end_of(recordings: &mut crate::recordings::Recordings, pad: &Pad) {
    end(std::mem::take(recordings));
    *recordings = pad.start();
    until("the store is open", || recordings.shared.store().is_some());
}

#[test]
fn a_terminal_whose_replay_is_over_keeps_its_name_and_its_text() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 40);
    let made = record(HOST, uid(1), START, 1000, 20, &words);
    host.add_segments(uid(1), &made);
    host.index(&[text_of(&made)], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    host.gone(&segment(1, 0));
    recordings.redial();
    let store = some(recordings.shared.store());
    until("the first segment is gone", || {
        !store.holds(HOST, &segment(1, 0))
    });
    // What is before the replay that is left opens as text.
    let found = answer(&recordings, "alpha", 1);
    let replay: Vec<bool> = found.hits.iter().map(|hit| hit.replayable).collect();
    // The last line of the first segment still stands where the second begins.
    assert_eq!(replay, [vec![true; 21], vec![false; 19]].concat());

    host.gone(&segment(1, 1));
    recordings.redial();
    until("all segments are gone", || store.find(uid(1)).is_none());
    drop(store);
    end_of(&mut recordings, &pad);
    let found = answer(&recordings, "alpha", 2);
    assert_eq!(texts(&found), newest_first(&words));
    let named =
        |hit: &Hit| (&*hit.name, &*hit.program, hit.replayable) == ("terminal 1", "agent", false);
    assert!(found.hits.iter().all(named));
    let player = recordings.player(uid(1));
    until("it opens as text", || {
        player.stage() == Stage::Text(Origin::Core)
    });
    let pages = recordings.pages(uid(1));
    let page = turned(&pages, Turn::Start);
    assert_eq!((page.name.as_str(), page.lines.len()), ("terminal 1", 40));
}

#[test]
fn forgetting_reaches_index_files_the_memory_and_the_answer_shown() {
    let host = Host::new(HOST, NOW);
    let texts: Vec<(u8, Vec<Made>)> = [1, 2]
        .map(|number| {
            (
                number,
                record(HOST, uid(number), START, 1000, 20, &lines("alpha", 40)),
            )
        })
        .into();
    for (number, made) in &texts {
        host.add_segments(uid(*number), made);
    }
    let old = host.index(&[text_of(&texts[0].1), text_of(&texts[1].1[..1])], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "alpha", 1);
    assert_eq!(found.hits.len(), 80);
    let shared = Arc::clone(&recordings.shared);
    assert!(!shared.hunt.library.holds_nothing_of(uid(1)));
    assert!(shared.hunt.library.bytes_of_blocks() > 0);
    let pages = recordings.pages(uid(1));
    until("a page is open", || {
        pages.page().is_some_and(|page| !page.lines.is_empty())
    });

    let began = std::time::Instant::now();
    recordings.control(TARGET, uid(1), Action::Forget);
    // Without another search, and without another look at the list.
    until("the answer shown has nothing of it", || {
        some(recordings.found())
            .hits
            .iter()
            .all(|hit| hit.uid == uid(2))
    });
    assert_eq!(some(recordings.found()).generation, 1);
    until("the page is closed", || {
        pages.page().is_none_or(|page| page.lines.is_empty())
    });
    let store = some(shared.store());
    until("the old index file is gone", || {
        !store.holds(HOST, &FileName::Index { id: old }) && files(&recordings, &store).len() == 2
    });
    // Not only when the list is looked at the next time.
    assert!(began.elapsed() < Duration::from_secs(8));
    until("nothing of it is in memory", || {
        shared.hunt.library.holds_nothing_of(uid(1))
    });
    let found = answer(&recordings, "alpha", 2);
    assert_eq!(found.hits.len(), 40);
    assert!(found.hits.iter().all(|hit| hit.uid == uid(2)));
    let id = uid(1).to_string();
    let folder = pad.folder.files();
    assert!(folder.keys().all(|name| !name.contains(&id)), "{folder:?}");
    let player = recordings.player(uid(1));
    until("nothing plays", || player.stage() == Stage::Gone);
    drop((pages, player, store, shared));

    // Nor after a start without a connection.
    lock(&pad.net.hosts).clear();
    end_of(&mut recordings, &pad);
    assert_eq!(answer(&recordings, "alpha", 3).hits.len(), 40);
}

#[test]
fn a_text_that_is_searched_while_the_host_merges_it_is_found() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 200);
    let made = record(HOST, uid(1), START, 1000, 20, &words);
    let texts = texts_of(&made).into_iter();
    let mut ids: Vec<u64> = texts.map(|text| host.index(&[text], &[])).collect();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let mut generation = 0;
    for _ in 0..5 {
        ids = vec![host.index(&[text_of(&made)], &ids)];
        recordings.redial();
        for _ in 0..40 {
            generation += 1;
            recordings.search(
                ["alpha", "line 19", "1"][generation as usize % 3],
                generation,
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    until("the last file is here", || {
        let store = some(recordings.shared.store());
        files(&recordings, &store) == [FileName::Index { id: ids[0] }]
    });
    let found = answer(&recordings, "alpha", generation + 1);
    assert_eq!((found.hits.len(), found.damaged), (200, 0));
}

#[test]
fn a_sentence_in_a_frame_is_one_place_and_reads_without_the_frame() {
    let host = Host::new(HOST, NOW);
    let mut words = lines("before", 5);
    let rows = [
        "╭────────────────╮",
        "│ 本番の証明書は │",
        "│ 明日の朝切れる │",
        "╰────────────────╯",
    ];
    words.extend(rows.map(String::from));
    // The same words again, later, are another place.
    words.extend(lines("between", 40));
    words.extend(rows.map(String::from));
    let made = record(HOST, uid(1), START, 1000, 100, &words);
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let sentence = "本番の証明書は\n明日の朝切れる";
    for generation in 1..=2 {
        // First out of the segment, then out of an index file.
        let found = answer(&recordings, "証明書は明日の朝", generation);
        assert_eq!(texts(&found), [sentence; 2]);
        for hit in found.hits.iter() {
            assert_eq!(&hit.text[hit.range.clone()], "証明書は\n明日の朝");
        }
        host.index(&[text_of(&made)], &[]);
        recordings.redial();
        let store = some(recordings.shared.store());
        until("the index file is here", || {
            matches!(files(&recordings, &store)[..], [FileName::Index { .. }])
        });
    }
}

#[test]
fn the_best_hits_come_first_and_the_others_after_them() {
    let host = Host::new(HOST, NOW);
    // Two terminals at the same time, in four index files each.
    for number in [1, 2] {
        let words = lines("alpha", 400);
        let made = record(
            HOST,
            uid(number),
            START.plus(u64::from(number)),
            1000,
            100,
            &words,
        );
        host.add_segments(uid(number), &made);
        for text in texts_of(&made) {
            host.index(&[text], &[]);
        }
    }
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let newest: Vec<_> = (0..400)
        .rev()
        .flat_map(|n| [2, 1].map(|number| (uid(number), format!("alpha line {n}"))))
        .collect();
    for generation in 1..=20 {
        recordings.search("alpha", generation);
        let mut shown = 0;
        until("the search is over", || {
            let found = recordings
                .found()
                .filter(|found| found.generation == generation);
            let Some(found) = found else { return false };
            // Whatever is shown while it goes on is in order.
            assert!(found.hits.is_sorted_by_key(|hit| std::cmp::Reverse(hit.at)));
            assert!(found.hits.len() >= shown, "nothing goes again");
            shown = found.hits.len();
            found.complete
        });
        let found = some(recordings.found());
        assert_eq!((found.hits.len(), found.more), (MAX_HITS, true));
        let hits = found.hits.iter().map(|hit| (hit.uid, hit.text.to_string()));
        assert!(hits.eq(newest[..MAX_HITS].iter().cloned()));
    }
}

#[test]
fn text_that_the_host_merged_is_found_until_the_merged_file_is_here() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 60);
    let made = record(HOST, uid(1), START, 1000, 20, &words);
    // Its replay is over: only index files have the words.
    let texts = texts_of(&made).into_iter();
    let old: Vec<u64> = texts.map(|text| host.index(&[text], &[])).collect();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let merged = FileName::Index { id: old[2] + 1 };
    // The line breaks each time the new file is asked for.
    let name = merged.clone();
    *lock(&host.twist) = Some(Box::new(move |ask, answer| {
        let asks = matches!(ask, yebisu_recall::sync::Ask::Get { name: of, .. } if *of == name);
        (!asks).then_some(answer)
    }));
    host.index(&[text_of(&made)], &old);
    recordings.redial();
    let store = some(recordings.shared.store());
    until("the list is read", || store.misses(HOST, &merged));
    drop(store);
    // Read at once: 60 lines are two answers.
    assert_eq!(texts_found(&recordings, 1), newest_first(&words));
    end_of(&mut recordings, &pad);
    assert_eq!(texts_found(&recordings, 2), newest_first(&words));

    *lock(&host.twist) = None;
    go(&mut recordings, &[TARGET]);
    let store = some(recordings.shared.store());
    assert_eq!(files(&recordings, &store), [merged]);
    assert_eq!(texts_found(&recordings, 3), newest_first(&words));
    let folder = pad.folder.files();
    let pieces = folder.keys().filter(|name| name.contains("/text/")).count();
    assert_eq!(pieces, 1, "{folder:?}");
}

fn texts_found(recordings: &crate::recordings::Recordings, generation: u64) -> Vec<String> {
    texts(&answer(recordings, "alpha", generation))
}

#[test]
fn an_index_file_that_still_has_a_forgotten_terminal_does_not_show_it() {
    let host = Host::new(HOST, NOW);
    // The terminal that goes has more hits than an answer, and newer ones.
    let words = lines("alpha", 40);
    let of = |number: u8, from: Moment, words: &[String]| {
        let made = record(HOST, uid(number), from, 1000, 200, words);
        host.add_segments(uid(number), &made);
        text_of(&made)
    };
    let texts = [
        of(1, START.plus(HOUR / 2), &lines("alpha beta", 1200)),
        of(2, START, &words),
    ];
    let old = FileName::Index {
        id: host.index(&texts, &[]),
    };
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "alpha", 1);
    assert!(found.more && found.hits.iter().all(|hit| hit.uid == uid(1)));
    // The host forgets it, and the line breaks before its list can be read.
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        (!matches!(ask, yebisu_recall::sync::Ask::List { .. })).then_some(answer)
    }));
    recordings.control(TARGET, uid(1), Action::Forget);
    let store = some(recordings.shared.store());
    until("it is forgotten here", || store.is_forgotten(uid(1)));
    drop(store);
    // The answer shown is not asked for again.
    until("the answer shown has nothing of it", || {
        let found = some(recordings.found());
        found.hits.iter().all(|hit| hit.uid == uid(2))
    });
    for generation in 2..=3 {
        let store = some(recordings.shared.store());
        assert!(store.holds(HOST, &old), "the test needs the old file");
        assert_eq!(texts_found(&recordings, generation), newest_first(&words));
        let pages = recordings.pages(uid(1));
        assert!(turned(&pages, Turn::End).lines.is_empty());
        let player = recordings.player(uid(1));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!matches!(player.stage(), Stage::Text(_) | Stage::Ready));
        drop((pages, player, store));
        end_of(&mut recordings, &pad);
    }
}

#[test]
fn an_answer_that_nobody_looks_at_loses_what_is_forgotten() {
    let host = Host::new(HOST, NOW);
    let made = record(HOST, uid(1), START, 1000, 20, &lines("alpha", 20));
    host.add_segments(uid(1), &made);
    host.index(&[text_of(&made)], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(texts_found(&recordings, 1).len(), 20);
    let library = &recordings.shared.hunt.library;
    assert!(library.bytes_of_blocks() > 0);
    // The field was emptied: no search runs that would give a new answer.
    recordings.search("", 2);
    recordings.control(TARGET, uid(1), Action::Forget);
    until("the last answer has nothing of it", || {
        some(recordings.found()).hits.is_empty()
    });
    assert_eq!(some(recordings.found()).generation, 1);
    let library = &recordings.shared.hunt.library;
    until("the memory has no part of the file", || {
        library.bytes_of_blocks() == 0
    });
}

#[test]
fn what_a_narrow_search_left_out_is_found_by_a_wide_one() {
    let host = Host::new(HOST, NOW);
    let early = imported(uid(1), START, 1000, &lines("alpha", 20));
    let late = imported(uid(2), START.plus(HOUR / 2), 1000, &lines("beta", 20));
    host.index(&[early, late], &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    for generation in [1, 3] {
        // The file is searched, and all that it has is too old.
        let scope = Scope {
            target: None,
            from: Some(START.plus(HOUR / 4)),
        };
        recordings.search_in("alph", scope, generation);
        until("the search is over", || {
            let found = recordings.found();
            found.is_some_and(|found| found.generation == generation && found.complete)
        });
        assert!(some(recordings.found()).hits.is_empty());
        assert_eq!(texts_found(&recordings, generation + 1).len(), 20);
    }
}

#[test]
fn an_answer_stays_whole_while_the_host_merges_what_it_is_of() {
    let host = Host::new(HOST, NOW);
    let words = lines("alpha", 400);
    let made = record(HOST, uid(1), START, 1000, 40, &words);
    let text = texts_of(&made).into_iter();
    let old: Vec<u64> = text.map(|text| host.index(&[text], &[])).collect();
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    assert_eq!(texts_found(&recordings, 1).len(), 400);
    std::thread::sleep(Duration::from_millis(400));
    let first = some(recordings.found());
    let new = host.index(&[text_of(&made)], &old);
    recordings.redial();
    let store = some(recordings.shared.store());
    until(
        "the merged file is here and the search was made again",
        || {
            let found = some(recordings.found());
            assert!(found.complete && found.hits.len() == 400);
            !Arc::ptr_eq(&found, &first) && store.holds(HOST, &FileName::Index { id: new })
        },
    );
    // The time of the search, not since the letter was typed.
    assert!(some(recordings.found()).took < Duration::from_millis(400));
}

#[test]
fn a_sign_typed_does_not_hide_what_has_the_words_without_it() {
    let host = Host::new(HOST, NOW);
    let old: Vec<String> = (0..600).map(|n| format!("> alpha {n}")).collect();
    let new = lines("alpha", 30);
    let both = [
        imported(uid(1), START, 1000, &old),
        imported(uid(2), START.plus(HOUR / 2), 1000, &new),
    ];
    host.index(&both, &[]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    // Those with the sign come first,
    let found = answer(&recordings, "> alpha", 1);
    assert!(found.more && found.hits.iter().all(|hit| hit.uid == uid(1)));
    // but here all of them are too old.
    let from = Some(START.plus(HOUR / 3));
    recordings.search_in("> alpha", Scope { target: None, from }, 2);
    until("the search is over", || {
        let found = recordings.found();
        found.is_some_and(|found| found.generation == 2 && found.complete)
    });
    let found = some(recordings.found());
    assert_eq!(texts(&found), newest_first(&new));
}

#[test]
fn segments_that_are_newer_than_enough_hits_are_searched_all_the_same() {
    let host = Host::new(HOST, NOW);
    host.index(&[imported(uid(1), START, 1, &lines("alpha old", 900))], &[]);
    // Not in an index file yet, and not read before the first search.
    let new = lines("alpha new", 200);
    let made = record(HOST, uid(2), START.plus(HOUR / 2), 1000, 20, &new);
    host.add_segments(uid(2), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings, &[TARGET]);
    let found = answer(&recordings, "alpha", 1);
    assert_eq!((found.hits.len(), found.more), (MAX_HITS, true));
    assert_eq!(texts(&found)[..200], newest_first(&new));
    // Older ones than those are left out.
    let shown = found.hits.iter().filter(|hit| hit.uid == uid(1)).count();
    assert_eq!(shown, MAX_HITS - 200);
}
