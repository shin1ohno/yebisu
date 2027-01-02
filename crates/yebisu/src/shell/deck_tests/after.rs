//! What the deck says of answers when a host goes away, another device
//! answers, or the app starts again.
use super::{
    hosts::{blocked, folder, killed, recorded},
    *,
};
use crate::ask::{deck::Flag, journal::Journal, ledger::NotSent};

impl Test<'_> {
    pub(super) fn drop_link(&mut self) {
        self.view.update(self.cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let backend = core.and_then(|core| core.backend());
            backend
                .unwrap_or_else(|| panic!("backend"))
                .core()
                .disconnect();
        });
    }

    pub(super) fn connect_again(&mut self) {
        let (backend, _) = self
            .host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock core: {e}"));
        self.view.update(self.cx, |this, cx| {
            this.terminal.core_test_backend = Some(backend);
            this.connect_named_core(HOST.into(), "default".into(), None, cx)
                .unwrap_or_else(|e| panic!("connect: {e}"));
        });
        self.wait("the connection", |this| {
            this.terminal.live.connected && this.shell.deck.links.reads(HOST)
        });
    }

    fn notes(&mut self) -> Vec<String> {
        self.read(|this| {
            let notes = this.shell.deck.deck.record().notes().iter();
            notes.map(|note| words::note(note, "pro-dev")).collect()
        })
    }

    /// Something keeps the deck from saying that nothing waits.
    fn gap(&mut self, words: &str) -> bool {
        self.read(|this| this.deck_gaps().iter().any(|gap| gap.contains(words)))
    }
}

/// It tells until the owner has read it, and not again after that.
#[gpui::test]
fn a_note_outlives_the_app(cx: &mut TestAppContext) {
    let root = folder("note");
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    test.keys("1");
    let own = test.sent(1)[0]["answer_id"].clone();
    test.keys("escape");
    let mut end = settled(1, "superseded", own.as_str());
    end["why"] = "gone".into();
    test.slot(3, end);
    test.wait("the note", |this| {
        this.shell.deck.deck.record().notes().len() == 1
    });
    test.wait("the badge", |_| true);
    assert!(
        test.drawn("answer-deck-badge"),
        "the closed deck tells of it"
    );
    killed(test);
    // The slot went on to something else.
    host.doc()
        .set_named_silent(&crate::ask::slot_name(3), Value::Null);
    let mut test = recorded(cx, &host, &root);
    test.wait("the note", |this| {
        this.shell.deck.deck.record().notes().len() == 1
    });
    // Of an earlier run only the host is known, and nothing else is said.
    let told = test.notes();
    assert!(
        told[0].contains("pro-dev") && told[0].contains("no effect"),
        "{told:?}"
    );
    assert!(!told[0].contains("allow"), "{told:?}");
    test.open();
    test.pass();
    test.click("answer-deck-notes-clear");
    assert_eq!(test.notes(), Vec::<String>::new());
    killed(test);
    let mut test = recorded(cx, &host, &root);
    test.wait("the reading", |this| {
        !this.deck_gaps().iter().any(|gap| gap.contains("Reading"))
    });
    assert_eq!(test.notes(), Vec::<String>::new(), "it was read");
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// Written, not confirmed, and the host goes away.
#[gpui::test]
fn an_open_answer_is_told_while_its_host_is_away(cx: &mut TestAppContext) {
    let root = folder("away");
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    test.keys("1");
    test.sent(1);
    test.drop_link();
    test.wait("not confirmed", |this| this.answer_deck_waiting() == 1);
    test.pass();
    test.click("answer-deck-show-new");
    test.pass();
    // It cannot be taken back over no connection, and says so.
    assert!(!test.drawn("answer-deck-take-back"));
    assert!(test.drawn("answer-deck-confirm-row"));
    killed(test);
    // The app starts again, and the host is not connected.
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (_, wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let journal = Journal::start(Some(root.clone()));
    view.update(cx, |this, _| {
        this.setup.busy = false;
        this.setup.hosts = vec![HOST.into()];
        this.shell.deck.links.enabled = true;
        this.shell.deck.journal = Some(journal);
    });
    let mut test = Test {
        view,
        host,
        wire,
        cx,
    };
    test.open();
    test.wait("the record", |this| {
        this.deck_gaps()
            .iter()
            .any(|gap| gap.contains("not confirmed"))
    });
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// The link goes while the answer can still be undone, and the question is
/// gone when it is back.
#[gpui::test]
fn an_answer_that_never_left_is_told(cx: &mut TestAppContext) {
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = start(cx, "default", host.clone(), |_| {});
    test.open_with(1);
    test.keys("1");
    test.drop_link();
    test.wait("its end", |this| {
        let deck = &this.shell.deck.deck;
        deck.held() == 0 && deck.tally().answered == 0
    });
    assert_eq!(test.written(), Vec::<Value>::new());
    host.doc()
        .set_named_silent(&crate::ask::slot_name(3), Value::Null);
    test.connect_again();
    test.wait("the note", |this| {
        this.shell.deck.deck.record().notes().len() == 1
    });
    assert!(test.notes()[0].contains("did not reach the agent"));
}

/// The helper gave the answer back while the app was gone: the app does not
/// know that, and does not say that a connection was lost.
#[gpui::test]
fn an_answer_of_an_earlier_run_is_called_void(cx: &mut TestAppContext) {
    let root = folder("void");
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    test.keys("1");
    test.sent(1);
    killed(test);
    host.doc()
        .set_named_silent(&crate::ask::slot_name(3), permission(1, "npm test"));
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    let flag = test.read(|this| {
        let item = this.shell.deck.deck.current();
        item.and_then(|item| item.flag.clone())
    });
    assert_eq!(flag, Some(Flag::NotSent(NotSent::Earlier)));
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// The deck never says that nothing waits while the last discovery names an
/// agent that does, in a space it does not show.
#[gpui::test]
fn an_agent_that_waits_in_another_space_is_counted(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[]);
    let status = json!({"app": "gemini", "state": "blocked", "kind": "permission",
        "msg": "Run rm", "title": "gemini"});
    let terminal = json!({"address": "t4", "state": "live", "name": "gemini",
        "title": "gemini", "argv": ["gemini"], "pid": 44, "status": status});
    let output = format!(
        "{}\n{}\n{}\n",
        json!(["default", ["c0ffee", [], 1]]),
        json!(["space-1", ["beef", [terminal], 2]]),
        json!({"agents": {"helper": true, "watch": true, "codex": false, "waiting": [],
            "silent": [], "more": 0}})
    );
    test.view.update(test.cx, |this, _| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core"))
            .publish_discovery(None, HOST, output.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"));
    });
    test.open();
    test.wait("the gap", |this| {
        this.deck_gaps()
            .iter()
            .any(|gap| gap.contains("wait in spaces"))
    });
}

/// Another device answered and no helper takes it: the agent still waits.
#[gpui::test]
fn an_answer_of_another_device_that_nobody_takes_is_no_end(cx: &mut TestAppContext) {
    let question = permission(1, "npm test");
    let mut test = connected(cx, "default", &[(3, question.clone())]);
    test.view.update(test.cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        core.statuses_mailbox().publish(vec![blocked("t1")]);
    });
    test.open_with(1);
    test.slot(
        3,
        json!({"v": 2, "id": question["id"], "state": "answered", "answer_id": "f".repeat(32),
            "shown_digest": digest_of(&question), "from": "yebisu",
            "answer": {"choice": "allow"}}),
    );
    test.wait("the answer", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| front.standing != Standing::Live)
    });
    let listed = |this: &Smoke| this.shell.deck.deck.record().elsewhere().len();
    assert_eq!(test.read(listed), 0, "nothing is decided yet");
    test.wait("the terminal that waits", |this| {
        this.answer_deck_waiting() == 1
    });
    assert!(test.gap("not taken yet"));
}

impl Test<'_> {
    fn discovered(&mut self, rows: &[Value]) {
        let agents = json!({"agents": {"helper": true, "watch": true, "codex": false,
            "waiting": [], "silent": [], "more": 0}});
        let rows = rows.iter().chain([&agents]);
        let output = rows.map(|row| format!("{row}\n")).collect::<String>();
        self.view.update(self.cx, |this, _| {
            let core = this.terminal.core.as_ref();
            core.unwrap_or_else(|| panic!("core"))
                .publish_discovery(None, HOST, output.as_bytes())
                .unwrap_or_else(|e| panic!("{e}"));
        });
    }
}

/// An answer that never left, or that came back, and then its question went.
#[gpui::test]
fn a_note_of_an_answer_that_did_not_arrive_outlives_the_app(cx: &mut TestAppContext) {
    for written in [false, true] {
        let root = folder(if written { "came-back" } else { "never-left" });
        let host = host_with(&[(3, permission(1, "npm test"))]);
        let mut test = recorded(cx, &host, &root);
        test.open_with(1);
        test.keys("1");
        if written {
            test.sent(1);
            test.keys("escape");
            test.slot(3, permission(1, "npm test"));
            test.wait("the card", |this| this.answer_deck_waiting() == 1);
        }
        test.slot(3, Value::Null);
        let noted = |this: &Smoke| this.shell.deck.deck.record().notes().len() == 1;
        test.wait("the note", noted);
        killed(test);
        let mut test = recorded(cx, &host, &root);
        test.wait("the note of before", noted);
        assert!(test.notes()[0].contains("pro-dev"), "{written}");
        test.open();
        test.pass();
        test.click("answer-deck-notes-clear");
        killed(test);
        let mut test = recorded(cx, &host, &root);
        test.wait("the reading", |this| {
            !this.deck_gaps().iter().any(|gap| gap.contains("Reading"))
        });
        assert_eq!(test.notes(), Vec::<String>::new(), "it was read");
        killed(test);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The link was dead already when the owner answered.
#[gpui::test]
fn answers_to_a_host_that_is_away_are_not_gone_without_a_word(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.keys("1");
    test.reads();
    test.keys("1");
    test.drop_link();
    test.wait("their end", |this| {
        let deck = &this.shell.deck.deck;
        deck.held() == 0 && deck.tally().answered == 0
    });
    assert_eq!(test.written(), Vec::<Value>::new());
    assert!(test.gap("2 of your answers did not reach it"));
    test.keys("escape");
    test.pass();
    assert!(
        test.drawn("answer-deck-badge"),
        "the closed deck tells of it"
    );
    test.connect_again();
    test.wait("the cards", |this| this.answer_deck_waiting() == 2);
    assert!(!test.gap("did not reach it"));
}

/// The app starts on another space and the host's questions cannot be read.
#[gpui::test]
fn an_answer_of_an_earlier_run_is_told_until_it_is_settled(cx: &mut TestAppContext) {
    let root = folder("unread");
    let host = host_with(&[(3, permission(1, "npm test"))]);
    let mut test = recorded(cx, &host, &root);
    test.open_with(1);
    test.keys("1");
    test.sent(1);
    killed(test);
    let journal = Journal::start(Some(root.clone()));
    let mut test = start(cx, "space-1", host, |this| {
        this.shell.deck.journal = Some(journal);
        this.shell.deck.links.dial = Some(std::sync::Arc::new(|_: &str| {
            Err(crate::Error::Ssh("timed out".into()))
        }));
    });
    test.open();
    test.wait("the failure", |this| {
        let gaps = this.deck_gaps();
        gaps.iter().any(|gap| gap.contains("could not be read"))
    });
    assert!(test.gap("not confirmed"));
    assert_eq!(test.read(|this| this.shell.deck.deck.on_the_way()), 0);
    killed(test);
    let _ = std::fs::remove_dir_all(&root);
}

/// A space whose server did not answer in time may hold an agent that waits.
#[gpui::test]
fn a_space_that_was_not_read_is_counted(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[]);
    test.discovered(&[
        json!(["default", ["c0ffee", [], 1]]),
        json!(["space-1", "unknown"]),
    ]);
    test.open();
    test.wait("the gap", |this| {
        let gaps = this.deck_gaps();
        gaps.iter()
            .any(|gap| gap.contains("1 space could not be read"))
    });
    // The list of the shown session keeps failing as well.
    let mailbox = test.read(|this| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core")).statuses_mailbox()
    });
    mailbox.clear();
    test.wait("both", |this| {
        let gaps = this.deck_gaps();
        gaps.iter()
            .any(|gap| gap.contains("2 spaces could not be read"))
    });
}
