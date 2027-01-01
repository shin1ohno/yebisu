use super::*;
use crate::store::support::{Bench, Hand, ok, uid};

fn there_and_back<T: Serialize + for<'de> Deserialize<'de>>(value: &T) -> T {
    let text = serde_json::to_string(value).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e} in {text}"))
}

#[test]
fn messages_survive_the_socket() {
    let status = Status {
        health: Health {
            recording: true,
            alive_at: Some(Moment(7)),
            terminals: 1,
            limit_bytes: 50_000_000_000,
            ..Health::default()
        },
        since: Moment(5),
        herdr1: [("herdr1:default".to_owned(), None)].into(),
        open: vec![TerminalStatus {
            uid: TerminalUid([9; 16]),
            session: "default".to_owned(),
            address: "t1".to_owned(),
            name: None,
            state: "paused".to_owned(),
            from: Moment(1),
            to: Moment(2),
        }],
        losses: [("link_lost".to_owned(), 3)].into(),
        ..Status::default()
    };
    let Reply::Status(back) = there_and_back(&Reply::Status(Box::new(status.clone()))) else {
        panic!("another message");
    };
    assert_eq!(back.health, status.health);
    assert_eq!(back.since, status.since);
    assert_eq!(back.open.len(), 1);
    assert_eq!(back.losses, status.losses);
    let act = Request::Act {
        action: Action::Forget,
        uid: TerminalUid([3; 16]),
    };
    assert_eq!(there_and_back(&act), act);
    assert_eq!(there_and_back(&Request::Status), Request::Status);
}

/// Settings with a typo stop the recorder, and so does a lost key of the masks.
/// The owner can still forget.
#[test]
fn forgetting_needs_neither_settings_nor_masks() {
    let bench = Bench::new();
    let store = bench.store();
    for terminal in 1..=2 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.end();
    }
    drop(store);
    let broken = "replay_dys = 3\n";
    ok(fs::write(bench.path().join("config.toml"), broken));
    ok(fs::remove_file(bench.path().join("mask.key")));
    let folder = |of| bench.path().join("terminals").join(uid(of).to_string());
    for terminal in 1..=2 {
        assert!(folder(terminal).exists());
        assert!(ok(command(bench.root(), Action::Forget, uid(terminal))));
        assert!(!folder(terminal).exists());
        assert!(!ok(command(bench.root(), Action::Forget, uid(terminal))));
    }
    // Everything else needs them.
    let why = command(bench.root(), Action::Pause, uid(1));
    assert!(matches!(why, Err(Error::Refused(_))), "{why:?}");
}

/// What was refused is not what was not found, over the socket as without it.
#[test]
fn the_reason_of_a_refusal_survives_the_socket() {
    let bench = Bench::new();
    let store = bench.store();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    hand.end();
    store.tick();
    let end = Stop::default();
    let status = || Ok(Status::default());
    let listener = ok(Listener::start(
        store.clone(),
        end.clone(),
        Arc::default(),
        status,
    ));
    let ask = |action, of| command(bench.root(), action, uid(of));
    assert!(matches!(ask(Action::Forget, 9), Err(Error::NoSuchTerminal)));
    assert!(matches!(ask(Action::Pause, 1), Err(Error::Refused(_))));
    assert!(ok(ask(Action::Forget, 1)));
    assert!(!end.load(Ordering::Relaxed));
    assert!(ok(ask_to_stop(&bench.path())));
    assert!(end.load(Ordering::Relaxed));
    listener.stop();
    assert!(!ok(ask_to_stop(&bench.path())));
}

/// A command without a recorder rewrites the text that others share with the
/// terminal it forgets.
#[test]
fn forgetting_without_a_recorder_spares_the_others() {
    let bench = Bench::new();
    let store = bench.indexed();
    for of in [1, 2] {
        let mut hand = Hand::new(&bench, &store, uid(of));
        hand.begin();
        hand.print("words\r\n");
        hand.end();
    }
    store.tick();
    assert_eq!(ok(store.feed_text(9)), 2);
    crate::text::merge::merge_all(&store);
    drop(Arc::into_inner(store));
    assert!(ok(command(bench.root(), Action::Forget, uid(1))));
    let texts = ok(bench.reader().texts());
    let covers = texts.iter().flat_map(|info| &info.covers);
    let left: Vec<TerminalUid> = covers.map(|cover| cover.uid).collect();
    assert_eq!(left, [uid(2)]);
    assert!(!ok(is_going(&bench.reader(), uid(1))));
}

/// A recorder that was stopped by a signal, or stands still for its disk, takes the
/// connection and says nothing. The owner hears which of the two is the matter.
#[test]
fn a_recorder_that_does_not_answer_is_said_to_run() {
    let bench = Bench::new();
    let _deaf = ok(UnixListener::bind(bench.path().join(SOCKET)));
    let since = Instant::now();
    let answer = ask_for(&bench.path(), &Request::Status, Duration::from_millis(300));
    let error = answer.err().map(|error| error.to_string());
    let error = error.unwrap_or_default();
    assert!(error.contains("runs, but has not answered"), "{error}");
    assert!(since.elapsed() < LITTLE);
}
