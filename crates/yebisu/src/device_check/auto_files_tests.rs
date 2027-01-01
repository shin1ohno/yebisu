use super::*;
use crate::device_check::bench_tests::scratch;
use yebisu_check::event::Event;

fn place(dir: &Path, seq: u64, claims: usize) -> Place {
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let gesture = catalog.gestures[0].clone();
    Place::new(dir.to_owned(), Arc::new(catalog), &gesture, seq, claims)
}

fn line(seq: u64) -> String {
    let event = Event::Launch { pid: 7 };
    let stamped = Stamped {
        ms: seq,
        seq,
        event,
    };
    serde_json::to_string(&stamped).unwrap_or_else(|error| panic!("{error}"))
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(dir.join(name), text).unwrap_or_else(|error| panic!("{error}"));
}

fn found(place: &Place, name: &str) -> String {
    match place.look(name) {
        Ok((found, last)) => format!("{found:?}, last {last}"),
        Err(error) => error.to_string(),
    }
}

/// What is on the disk counts, not what the session has in memory: before the
/// worker has written it there is no answer.
#[test]
fn a_check_waits_for_the_files() {
    let dir = scratch("auto-files");
    let name = "kept:launch";
    assert!(
        found(&place(&dir, 1, 0), name).contains("os error 2"),
        "no record"
    );
    write(&dir, store::EVENTS, &format!("{}\n", line(1)));
    assert!(
        found(&place(&dir, 2, 0), name).contains("not on the disk"),
        "event 2 is missing"
    );
    let at = place(&dir, 1, 0);
    assert!(found(&at, name).contains("no results yet"));
    // The same attempt looks again and finds more. A line that is still being
    // written is none yet.
    write(
        &dir,
        store::EVENTS,
        &format!("{}\n{}\n{{\"ms\":3", line(1), line(2)),
    );
    assert!(found(&place(&dir, 2, 0), name).contains("no results yet"));
    assert!(found(&place(&dir, 3, 0), name).contains("not on the disk"));
    let results = serde_json::json!({"build": crate::device_check::auto::build(),
        "session": "20270102T003000Z", "started": "2027-01-02T09:30:00+09:00", "finished": false,
        "claims": [], "items": []});
    write(&dir, store::RESULTS, &results.to_string());
    assert!(found(&at, name).contains("Good"), "{}", found(&at, name));
    assert!(
        found(&place(&dir, 1, 1), name).contains("not on the disk"),
        "a claim is missing"
    );
    // A record with a hole is no record.
    write(&dir, store::EVENTS, &format!("{}\n{}\n", line(1), line(3)));
    assert!(!found(&place(&dir, 3, 0), name).contains("Good"));
    let _ = std::fs::remove_dir_all(dir);
}

/// What has to appear on the screen is looked for again; what is over is not.
#[test]
fn only_what_may_still_come_is_looked_for_again() {
    let dir = scratch("auto-files-live");
    write(&dir, store::EVENTS, &format!("{}\n", line(1)));
    let at = place(&dir, 1, 0);
    assert!(found(&at, "arranged:link=h1").ends_with("last false"));
    assert!(found(&at, "kind:dc-p4/").ends_with("last true"));
    assert!(at.patience("quiet:h1") < at.planned);
    assert!(at.patience("kind:dc-p4/") < at.planned);
    let mut long = place(&dir, 1, 0);
    long.planned = Duration::from_secs(60);
    assert_eq!(long.patience("kind:dc-p4/"), WRITTEN);
    assert!(long.patience("quiet:h1") > WRITTEN);
    for name in LIVE {
        assert!(
            [
                "arranged:link=h1",
                "delays:h1/p1=1",
                "host_hello:h1",
                "host_prefix:h1=ctrl-a",
                "host_search:h1",
                "image_read:1x1",
                "image_sent:1x1",
                "key_row:pager",
                "quiet:h1",
                "reports_follow:h1"
            ]
            .iter()
            .any(|known| known.starts_with(name) && review::knows(known) == Some(Ok(()))),
            "{name} is no check"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
