use super::{Receiver, forget, is_wanted, session};
use crate::{
    config::Exclude,
    import::{self, Fact, FactKind, Sink, Voice},
    store::{
        Store,
        support::{Bench, kill_after, ok, uid},
    },
    text::search::search,
};
use yebisu_recall::{
    extract::Line,
    model::{Moment, Origin, Place, Record, TerminalUid},
};

fn record(address: &str, parent: Option<&str>) -> Record {
    Record {
        origin: Origin::ClaudeRecord,
        address: address.to_owned(),
        name: Some(format!("the plan of {address}")),
        cwd: "/home/somebody/work".to_owned(),
        parent: parent.map(str::to_owned),
        ..Record::default()
    }
}

fn line(of: TerminalUid, seq: u64, text: &str) -> Line {
    let at = Moment(1_700_000_000_000 + seq);
    Line {
        place: Place { uid: of, at, seq },
        until: at,
        text: text.to_owned(),
        joins_next: false,
    }
}

/// Reads bytes `from..to` of a record, a line for every ten of them, as an import
/// does.
fn read(store: &Store, of: u8, from: u64, to: u64) -> std::io::Result<()> {
    let exclude = Exclude::default();
    let mut receiver = ok(Receiver::new(store, &exclude));
    receiver.begin(uid(of), &record(&format!("s{of}.jsonl"), None), from);
    for seq in (from..to).step_by(10) {
        receiver.line(
            Voice::Assistant,
            line(uid(of), seq, &format!("words {seq:05}")),
        );
    }
    receiver.keep()
}

/// The places at which a phrase is found.
fn places(bench: &Bench, words: &str) -> Vec<(u8, u64)> {
    let found = ok(search(&mut bench.reader(), words, 1000, bench.now()));
    let hits = found.map(|found| found.hits).unwrap_or_default();
    let mut places: Vec<_> = hits
        .iter()
        .map(|hit| (hit.rank.uid.0[0], hit.rank.seq))
        .collect();
    places.sort_unstable();
    places
}

fn all(of: u8, to: u64) -> Vec<(u8, u64)> {
    (0..to).step_by(10).map(|seq| (of, seq)).collect()
}

#[test]
fn a_record_grows_and_is_replaced() {
    let bench = Bench::new();
    let store = bench.indexed();
    ok(read(&store, 1, 0, 100));
    ok(read(&store, 2, 0, 50));
    ok(read(&store, 1, 100, 200));
    let both = |one: u64| [all(1, one), all(2, 50)].concat();
    assert_eq!(places(&bench, "words"), both(200));
    // A crash before the import knew that these were kept: they come again.
    ok(read(&store, 1, 100, 200));
    assert_eq!(places(&bench, "words"), both(200));
    crate::text::merge::merge_all(&store);
    ok(read(&store, 1, 70, 90));
    assert_eq!(places(&bench, "words"), both(90));
    let covers = ok(store.texts().list())
        .into_iter()
        .flat_map(|info| info.covers);
    let mut covers: Vec<_> = covers.map(|cover| (cover.uid.0[0], cover.bytes)).collect();
    covers.sort_unstable();
    assert_eq!(
        covers,
        [(1, Some((0, 60))), (1, Some((70, 80))), (2, Some((0, 40)))]
    );
    // The file was written anew.
    ok(read(&store, 1, 0, 20));
    assert_eq!(places(&bench, "words"), both(20));
}

#[test]
fn a_kill_neither_loses_nor_doubles_a_line() {
    let bench = Bench::new();
    ok(read(&bench.indexed(), 1, 0, 100));
    ok(read(&bench.indexed(), 2, 0, 50));
    let before = bench.picture();
    let mut kills = 0;
    for steps in 0.. {
        bench.restore(&before);
        let store = bench.indexed();
        let done = kill_after(steps, || ok(read(&store, 1, 60, 150)));
        drop(store);
        ok(read(&bench.indexed(), 1, 60, 150));
        assert_eq!(
            places(&bench, "words"),
            [all(1, 150), all(2, 50)].concat(),
            "{steps}"
        );
        if done {
            break;
        }
        kills += 1;
    }
    assert!(kills > 5, "{kills}");
}

#[test]
fn a_full_disk_keeps_the_import_waiting() {
    let bench = Bench::new();
    let store = bench.indexed();
    bench.disk.fill(100);
    assert!(read(&store, 1, 0, 100).is_err());
    bench.disk.free();
    ok(read(&store, 1, 0, 100));
    assert_eq!(places(&bench, "words"), all(1, 100));
}

/// Sub-agents and tool outputs belong to their session, those that come later
/// too.
#[test]
fn a_session_is_forgotten_with_everything_below_it() {
    let bench = Bench::new();
    let store = bench.indexed();
    let exclude = Exclude::default();
    let family = [
        (1, record("a.jsonl", None)),
        (2, record("a/sub.jsonl", Some("a.jsonl"))),
        (3, record("a/sub/tool", Some("a/sub.jsonl"))),
        (4, record("b.jsonl", None)),
    ];
    let mut receiver = ok(Receiver::new(&store, &exclude));
    for (of, record) in &family {
        receiver.begin(uid(*of), record, 0);
        receiver.line(Voice::Human, line(uid(*of), 0, "words of all"));
    }
    ok(receiver.keep());
    assert_eq!(places(&bench, "words").len(), 4);
    assert!(ok(forget(&store, uid(1), Store::forget)));
    assert_eq!(places(&bench, "words"), [(4, 0)]);
    let late = record("a/late.jsonl", Some("a.jsonl"));
    assert!(!receiver.wants(&late, Some("/home/somebody/work")));
    assert!(receiver.wants(&record("b/sub.jsonl", Some("b.jsonl")), None));
    drop(receiver);
    drop(store);
    // Also after a start.
    let store = bench.indexed();
    let host = store.root().host();
    assert!(store.is_forgotten(session(host, Origin::ClaudeRecord, "a.jsonl")));
    assert_eq!(bench.problems(), Vec::<String>::new());
}

#[test]
fn excluded_directories_stay_out() {
    let exclude = Exclude {
        directories: vec!["/home/somebody/private".to_owned()],
        ..Exclude::default()
    };
    let one = record("a.jsonl", None);
    assert!(is_wanted(&exclude, &one, Some("/home/somebody/work")));
    assert!(!is_wanted(
        &exclude,
        &one,
        Some("/home/somebody/private/diary")
    ));
    assert!(!is_wanted(&exclude, &one, None));
    assert!(is_wanted(&Exclude::default(), &one, None));
}

/// Whoever reads the record sees where a part of it is missing.
#[test]
fn what_could_not_be_read_is_said_at_its_place() {
    let bench = Bench::new();
    let store = bench.indexed();
    let exclude = Exclude::default();
    let mut receiver = ok(Receiver::new(&store, &exclude));
    receiver.begin(uid(1), &record("a.jsonl", None), 0);
    receiver.line(Voice::Human, line(uid(1), 0, "before"));
    receiver.fact(Fact {
        place: line(uid(1), 7, "").place,
        kind: FactKind::Unread { bytes: Some(90) },
    });
    ok(receiver.keep());
    assert_eq!(
        places(&bench, "90 bytes of this record could not be read"),
        [(1, 7)]
    );
}

/// The whole way from the agents' folders, masked, with the real reader.
#[test]
fn a_real_record_is_found_and_its_secrets_are_not() {
    let bench = Bench::new();
    let store = bench.indexed();
    let home = ok(tempfile::TempDir::new());
    let projects = home.path().join(".claude/projects/-home-somebody-work");
    ok(std::fs::create_dir_all(&projects));
    let token = concat!("ghp", "_Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9k");
    let row = |text: &str, at: &str| {
        format!(
            r#"{{"type":"user","uuid":"{at}","timestamp":"2026-12-01T00:00:{at}.000Z","cwd":"/home/somebody/work","sessionId":"5f0c4a4e-0000-4000-8000-000000000001","message":{{"role":"user","content":"{text}"}}}}"#
        ) + "\n"
    };
    let path = projects.join("5f0c4a4e-0000-4000-8000-000000000001.jsonl");
    let text = row("plant the lemon tree", "01") + &row(&format!("the token is {token}"), "02");
    ok(std::fs::write(&path, text));
    let roots = import::Roots::of_home(home.path(), None);
    let host = store.root().host();
    let state = bench.path().join("import");
    let mut importer = ok(import::Importer::open(host, roots, &state));
    let rules = ok(crate::mask::Rules::load(b"a key for tests"));
    let exclude = Exclude::default();
    let mut pass = || {
        let mut receiver = ok(Receiver::new(&store, &exclude));
        ok(importer.pass(&rules, &mut receiver, import::Pace::default()))
    };
    assert_eq!(pass().read, 1);
    assert_eq!(places(&bench, "lemon tree").len(), 1);
    assert_eq!(places(&bench, "the token is").len(), 1);
    assert!(places(&bench, &token[4..]).is_empty());
    let more = row("water the lemon tree", "03");
    let mut file = ok(std::fs::OpenOptions::new().append(true).open(&path));
    ok(std::io::Write::write_all(&mut file, more.as_bytes()));
    assert_eq!(pass().read, 1);
    assert_eq!(places(&bench, "lemon tree").len(), 2);
    let record = ok(store.texts().list()).remove(0).covers.remove(0).record;
    assert_eq!(
        record.map(|record| record.origin),
        Some(Origin::ClaudeRecord)
    );
}
