use super::*;
use crate::{
    mask::Rules,
    night::Night,
    store::support::{Bench, Hand, ok, uid},
};
use std::{fs, path::Path};
use yebisu_recall::{model::Event, report::Fact as Told};

const SESSION: &str = "4d5e0afe-e0a1-4b70-86e6-b43c86def963";

fn line(kind: &str, at: &str, cwd: &str, message: serde_json::Value) -> String {
    let row = serde_json::json!({
        "type": kind, "timestamp": at, "cwd": cwd, "sessionId": SESSION, "message": message,
    });
    format!("{row}\n")
}

fn said(at: &str, cwd: &str, text: &str) -> String {
    let content = serde_json::json!([{ "type": "text", "text": text }]);
    let message = serde_json::json!({
        "id": at, "role": "assistant", "stop_reason": "end_turn", "content": content,
    });
    line("assistant", at, cwd, message)
}

/// A home with one record: two lines from an open folder, one from a closed one.
fn home(folder: &Path) -> Roots {
    let path = folder.join(format!(".claude/projects/-work/{SESSION}.jsonl"));
    ok(fs::create_dir_all(path.parent().unwrap_or(folder)));
    let prompt = serde_json::json!({ "role": "user", "content": "Sort the lists" });
    let rows = [
        line("user", "2026-12-24T10:00:00Z", "/work", prompt),
        said("2026-12-24T10:00:05Z", "/closed/x", "This one is private."),
        said(
            "2026-12-24T10:00:09Z",
            "/work",
            "All of the lists are sorted.",
        ),
    ];
    ok(fs::write(path, rows.concat()));
    Roots::of_home(folder, None)
}

fn read(
    roots: &Roots,
    closed: &str,
    is_forgotten: &(dyn Fn(TerminalUid) -> bool + Sync),
) -> Vec<Session> {
    let rules = ok(Rules::load(b"a key for a test"));
    let exclude = Exclude {
        directories: vec![closed.to_owned()],
        ..Exclude::default()
    };
    let wanted = Wanted {
        host: HostId([1; 16]),
        roots,
        exclude: &exclude,
        mask: &rules,
        is_forgotten,
        times: (Moment(0), Moment(u64::MAX >> 1)),
        gone: &AtomicBool::new(false),
    };
    ok(sessions(&wanted)).0
}

/// What the owner does not want recorded, or has forgotten, is not in a report either.
#[test]
fn excluded_and_forgotten_records() {
    let dir = ok(tempfile::tempdir());
    let roots = home(dir.path());
    let all = read(&roots, "/closed", &|_| false);
    let told = format!("{all:?}");
    assert_eq!(all.len(), 1);
    assert!(
        told.contains("All of the lists") && !told.contains("private"),
        "{told}"
    );
    let moved = |fact: &&Fact| matches!(&fact.kind, FactKind::Moved { to } if to == "/work");
    assert!(all[0].facts.iter().any(|fact| moved(&fact)), "{told}");
    assert_eq!(read(&roots, "/work", &|_| false), []);
    let uid = all[0].uid;
    assert_eq!(read(&roots, "/none", &|one| one == uid), []);
}

/// A helper of a forgotten session has its own file, and is forgotten with it.
#[test]
fn a_helper_of_a_forgotten_session() {
    let dir = ok(tempfile::tempdir());
    let roots = home(dir.path());
    let folder = dir
        .path()
        .join(format!(".claude/projects/-work/{SESSION}/subagents"));
    ok(fs::create_dir_all(&folder));
    let words = said(
        "2026-12-24T10:00:07Z",
        "/work",
        "The helper has sorted them.",
    );
    ok(fs::write(folder.join("agent-a1.jsonl"), words));
    assert_eq!(read(&roots, "/none", &|_| false).len(), 2);
    let above = session(
        HostId([1; 16]),
        yebisu_recall::model::Origin::ClaudeRecord,
        &format!("{SESSION}.jsonl"),
    );
    let left = read(&roots, "/none", &|one| one == above);
    assert!(!format!("{left:?}").contains("The helper"), "{left:?}");
}

/// An agent that says very much loses what it said first, never the last words.
#[test]
fn the_newest_facts_of_a_long_session_stay() {
    let mut listener = Listener {
        host: HostId([1; 16]),
        exclude: &Exclude::default(),
        is_forgotten: &|_| false,
        session: None,
        folder: None,
        bytes: 0,
    };
    import::Sink::begin(&mut listener, uid(1), &Record::default(), 0);
    for at in 0..2_000 {
        import::Sink::fact(
            &mut listener,
            Fact {
                place: yebisu_recall::model::Place {
                    uid: uid(1),
                    at: Moment(at),
                    seq: at,
                },
                kind: FactKind::Said {
                    text: "x".repeat(10_000),
                },
            },
        );
    }
    let facts = listener
        .session
        .map(|session| session.facts)
        .unwrap_or_default();
    assert!(facts.len() < 2 * MOST / 10_000);
    assert_eq!(facts.last().map(|fact| fact.place.seq), Some(1_999));
}

/// Without `import = true` no record is opened for a report.
#[test]
fn records_are_read_only_when_the_owner_says_so() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.print("$ make\r\n");
    bench.pass(5_000);
    store.beat();
    let mut night = ok(Night::open(bench.reader(), bench.now()));
    let (report, _) = ok(night.report(Moment(0), bench.now()));
    assert_eq!(report.beside.records, []);
    let is_said = |one: &yebisu_recall::report::Row| {
        one.facts
            .iter()
            .any(|one| matches!(one.fact, Told::Said { .. }))
    };
    assert!(!report.rows.iter().any(is_said));
    let _ = Event::Title(String::new());
}
