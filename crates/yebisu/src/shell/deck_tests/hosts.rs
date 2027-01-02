//! Hosts that come and go, an app that starts again, and the way to a
//! terminal.
use super::*;
use crate::ask::{deck::Flag, journal::Journal};
use sheprd_core_client::CoreStatus;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

pub(super) fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("yebisu-deck-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// The app starts with the record in `root`.
pub(super) fn recorded<'a>(cx: &'a mut TestAppContext, host: &Host, root: &Path) -> Test<'a> {
    let root = root.to_owned();
    start(cx, "default", host.clone(), |this| {
        this.shell.deck.journal = Some(Journal::start(Some(root)));
    })
}

/// The app is gone without a chance to do anything.
pub(super) fn killed(test: Test<'_>) {
    let Test { view, cx, .. } = test;
    view.update(cx, |this, _| {
        this.shell.deck = AnswerDeckState::default();
        this.terminal.core = None;
    });
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
}

fn lines(root: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(root.join("yebisu-answer-deck.jsonl"));
    let text = text.unwrap_or_default();
    let lines = text.lines().map(serde_json::from_str);
    lines.filter_map(Result::ok).collect()
}

/// An answer was written and nobody took it; the app is killed. The next
/// start makes that answer void before the question can be answered again.
#[gpui::test]
fn an_answer_without_an_end_is_fenced_after_a_restart(cx: &mut TestAppContext) {
    let root = folder("fence");
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    test.keys("1");
    let own = test.sent(1)[0]["answer_id"].clone();
    killed(test);
    // The core lost it with its state; the question stands there as before.
    host.doc()
        .set_named_silent(&crate::ask::slot_name(3), permission(1, "npm test"));
    let mut test = recorded(cx, &host, &root);
    let fence = test.wait_written(2)[1].clone();
    assert_eq!(fence, permission(1, "npm test"), "the same question again");
    test.open_with(1);
    test.keys("3");
    let written = test.sent(3);
    assert_eq!(written[2]["answer"]["choice"], "stop");
    assert_ne!(written[2]["answer_id"], own);
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// An answer that was used is over: a later start leaves the slot alone.
#[gpui::test]
fn an_answer_with_an_end_is_over_after_a_restart(cx: &mut TestAppContext) {
    let root = folder("outcome");
    let host = host_with(&[(3, permission(1, "npm test")), (4, permission(2, "make"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(2);
    settle(Duration::from_millis(600));
    test.keys("1");
    let own = test.sent(1)[0]["answer_id"].clone();
    test.slot(3, settled(1, "applied", own.as_str()));
    test.wait("the end", |this| {
        this.shell.deck.deck.tally().delivered == 1
    });
    // One that goes out because the deck closes has its time as well.
    test.pass();
    test.keys("3 escape");
    let second = test.wait_written(2)[1]["answer_id"].clone();
    test.slot(4, settled(2, "received", second.as_str()));
    test.wait("the receipt", |this| {
        this.shell.deck.deck.tally().delivered == 2
    });
    killed(test);
    let written = lines(&root);
    let cards = written.iter().filter(|line| line["kind"] == "card");
    let times = cards.map(|line| line["into_visit_ms"].as_u64().unwrap_or_default());
    let times = times.collect::<Vec<_>>();
    assert!(times.len() == 2 && times[0] >= 600 && times[1] > times[0]);
    assert!(
        times[0] < 2600,
        "the press counts, not the sending: {times:?}"
    );
    // The first is asked again with the same words, and the second turns out
    // to have had no effect.
    host.doc()
        .set_named_silent(&crate::ask::slot_name(3), permission(1, "npm test"));
    host.doc().set_named_silent(
        &crate::ask::slot_name(4),
        settled(2, "superseded", second.as_str()),
    );
    let mut test = recorded(cx, &host, &root);
    test.wait("the note", |this| {
        this.shell.deck.deck.record().notes().len() == 1
    });
    test.open_with(1);
    assert_eq!(test.written().len(), 2, "nothing was fenced");
    assert_eq!(
        test.read(|this| this.shell.deck.deck.tally().delivered),
        0,
        "it was counted in the night before"
    );
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// Nobody took the answer: after 5 s its card has a button to take it back.
#[gpui::test]
fn take_back_brings_the_question_again(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    test.keys("1");
    test.sent(1);
    test.wait("the unconfirmed answer", |this| {
        this.answer_deck_waiting() == 1
    });
    test.pass();
    test.click("answer-deck-show-new");
    test.pass();
    test.click("answer-deck-take-back");
    assert_eq!(test.wait_written(2)[1], permission(1, "npm test"));
    test.wait("its end", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| front.standing != Standing::Live)
    });
    test.pass();
    test.click("answer-deck-next");
    let flag = test.read(|this| {
        let item = this.shell.deck.deck.current();
        item.and_then(|item| item.flag.clone())
    });
    assert_eq!(flag, Some(Flag::TakenBack));
    test.pass();
    test.keys("3");
    assert_eq!(test.sent(3)[2]["answer"]["choice"], "stop");
}

pub(super) fn blocked(address: &str) -> CoreStatus {
    let status = json!({"app": "claude", "state": "blocked", "kind": "auth", "msg": "Sign in",
        "title": "claude"});
    let status = serde_json::from_value(status).unwrap_or_else(|e| panic!("{e}"));
    CoreStatus {
        address: address.into(),
        status: Some(status),
    }
}

/// The link ends: what waited there is not known any more.
#[gpui::test]
fn notices_go_with_their_link(cx: &mut TestAppContext) {
    for session in ["space-1", "default"] {
        let mut test = connected(cx, session, &[]);
        test.view.update(test.cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            core.statuses_mailbox().publish(vec![blocked("t1")]);
        });
        test.wait("the notice", |this| this.answer_deck_waiting() == 1);
        test.view.update(test.cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let backend = core.and_then(|core| core.backend());
            backend
                .unwrap_or_else(|| panic!("backend"))
                .core()
                .disconnect();
        });
        test.wait("no notice", |this| this.answer_deck_waiting() == 0);
    }
}

/// Why a host cannot be read, in its own words, and how often it is tried.
#[gpui::test]
fn a_host_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    for (none, words) in [(true, "no default session"), (false, "could not be read")] {
        let dials = Arc::new(AtomicUsize::new(0));
        let counted = dials.clone();
        let mut test = start(cx, "space-1", Host::default(), move |this| {
            this.shell.deck.links.dial = Some(Arc::new(move |_: &str| {
                assert!(crate::et::registry::dialed().is_some(), "it can be revoked");
                counted.fetch_add(1, Ordering::SeqCst);
                Err(if none {
                    crate::Error::NoDefaultSession
                } else {
                    crate::Error::Ssh("timed out".into())
                })
            }));
        });
        let begun = clock::now();
        test.open();
        test.wait_still(words, |this| {
            let gaps = this.deck_gaps();
            gaps.iter().any(|gap| gap.contains(words))
        });
        // The waits grow: the clock of these dials is the test's.
        let wait = |test: &mut Test<'_>, later: u64, want: usize| {
            let deadline = Instant::now() + BOUND;
            let now = begun + Duration::from_secs(later);
            test.view
                .update(test.cx, |this, _| this.sync_deck_links(now));
            while dials.load(Ordering::SeqCst) < want {
                assert!(Instant::now() < deadline, "no dial after {later} s");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(dials.load(Ordering::SeqCst), want, "after {later} s");
        };
        let mut want = dials.load(Ordering::SeqCst);
        for (later, dialed) in [
            (4, false),
            (6, true),
            (15, false),
            (17, true),
            (46, false),
            (48, true),
            (107, false),
            (109, true),
            (168, false),
            (170, true),
        ] {
            want += usize::from(dialed);
            wait(&mut test, later, want);
        }
    }
}

/// T on a card of another space, right after an answer: until that is
/// written the terminal that was shown before is still there, and gets no
/// key.
#[gpui::test]
fn no_key_reaches_the_terminal_that_was_shown_before(cx: &mut TestAppContext) {
    let slots = [
        (3, permission(1, "npm test")),
        (4, in_session(&permission(2, "make"), "space-9", true)),
    ];
    let mut test = connected(cx, "default", &slots);
    let view = test.view.clone();
    test.open_with(2);
    test.keys("1");
    test.pass();
    let (backend, _wire) = test
        .host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    test.view.update(test.cx, |this, _| {
        this.terminal.core_test_backend = Some(backend);
    });
    test.host.doc().hold_sets();
    test.keys("cmd-o 1 l s enter");
    test.wait("a poll", |_| true);
    test.keys("2 y");
    assert!(test.read(|this| this.answer_deck_open()), "it says so");
    assert!(test.drawn("answer-deck-opening"));
    assert!(test.wire.try_recv().is_err());
    test.host.doc().release_sets();
    test.wait("the other space", |this| {
        let core = this.terminal.core.as_ref();
        core.is_some_and(|core| core.name() == "space-9") && !this.answer_deck_open()
    });
    test.cx.update(|window, cx| {
        view.update(cx, |this, _| {
            assert!(this.terminal_focus.is_focused(window), "it has the keys");
        });
    });
    let choices = test.wait_written(2);
    let choices = choices.iter().map(|value| &value["answer"]["choice"]);
    assert_eq!(choices.collect::<Vec<_>>(), ["allow", "release"]);
    assert!(test.wire.try_recv().is_err());
}
