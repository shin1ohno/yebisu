//! A whole night, from the first card to the end.
use super::*;

/// The built-in night of the QA mode from the first card to the end, with
/// Return where a recommendation can be taken and a digit where it cannot.
#[gpui::test]
fn a_whole_night_is_answered(cx: &mut TestAppContext) {
    let night = qa::Night::load().unwrap_or_else(|e| panic!("{e}"));
    let cards = night.cards();
    let mut test = connected(cx, "default", &[]);
    night
        .clone()
        .play(&test.host, Duration::from_secs(30))
        .unwrap_or_else(|e| panic!("{e}"));
    test.view.update(test.cx, |this, _| {
        // The slots were filled without an event: read them all again.
        this.shell.deck.links.forget_hosts();
    });
    test.wait("the night", |this| this.answer_deck_waiting() == cards);
    test.open_with(cards);
    let mut presses = 0;
    let mut pressed = Vec::new();
    while test.standing().is_some() {
        presses += 1;
        assert!(presses < 4 * cards, "the night does not end");
        // He reads the next card for a second.
        test.wait("him", |this| {
            let (deck, now) = (&this.shell.deck, clock::now());
            deck.return_counts(now) && deck.press_counts(now)
        });
        test.pass();
        let before = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        let shown = test.read(|this| {
            let item = this.shell.deck.deck.current()?;
            let (card, drawn) = (item.card()?, item.drawn()?);
            let made = item.recommendation();
            let reply = made.and_then(|made| crate::ask::deck::press::recommended(card, made));
            let first = || {
                let first = card.drawn_choices().next();
                let first = first.filter(|_| !card.is_form());
                Some(first.map_or_else(|| "answer".to_owned(), |choice| choice.key.clone()))
            };
            let choice = reply.map(|reply| reply.choice).or_else(first)?;
            Some((drawn.id.clone(), choice))
        });
        test.keys("enter");
        let now = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        if now == before && test.standing() == Some(Standing::Live) {
            // It takes two steps: the first number, or what has to be read,
            // then Return.
            if !test.spelled() {
                test.keys("1");
            }
            test.keys("enter");
        }
        let now = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        if now != before {
            pressed.extend(shown);
        }
        // The night's helper takes one answer after the other in real time, and
        // the deck's clock does not wait for it: an answer may not grow late.
        test.wait("the helper", |this| this.shell.deck.deck.on_the_way() < 4);
    }
    test.wait("every receipt", |this| {
        this.shell.deck.deck.on_the_way() == 0 && this.shell.deck.deck.held() == 0
    });
    let state = test.read(|this| this.answer_deck_state(view::Class::Wide));
    // One question changed before it was reached, one came later.
    assert_eq!(state["answered"], cards + 1, "{state}");
    assert_eq!(state["received"], cards + 1, "{state}");
    assert_eq!(
        (&state["phase"], &state["problems"]),
        (&json!("end"), &json!(0))
    );
    // Every answer is the one that was pressed, and names the words that
    // stood in the slot it was written to.
    let answers = test.host.doc().sets();
    let answers = answers.iter().filter(|(set, _)| set["state"] == "answered");
    let given = answers.map(|(set, _)| {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (text(&set["id"]), text(&set["answer"]["choice"]))
    });
    pressed.sort();
    let mut given = given.collect::<Vec<_>>();
    given.sort();
    given.dedup();
    for answer in &given {
        assert!(pressed.contains(answer), "{answer:?} was never pressed");
    }
    assert_eq!(given.len(), cards + 1);
    let mut compared = 0;
    for slot in 0..=u8::MAX {
        for (value, version) in test.host.doc().sets_named(&crate::ask::slot_name(slot)) {
            let asked = night.asked(slot, version);
            let asked = asked.unwrap_or_else(|| panic!("{slot} at {version}"));
            assert_eq!(value["shown_digest"], digest_of(&asked), "{slot}");
            compared += 1;
        }
    }
    assert!(compared > cards);
}

/// What DeckQA.swift waits for before it presses.
#[gpui::test]
fn qa_state_tells_when_the_screen_takes_presses(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    let told = |this: &Smoke| {
        let state = this.answer_deck_state(view::Class::Wide);
        ["ready", "press_counts", "return_counts"].map(|name| state[name] == json!(true))
    };
    assert_eq!(test.read(told), [true, true, true]);
    let covered = test.view.update(test.cx, |this, _| {
        this.shell.deck.deck.covered(clock::now());
        told(this)
    });
    assert_eq!(covered, [false, true, true]);
    test.pass();
    // Behind an answer the next card is there before anybody can have read it.
    test.keys("1");
    test.pass();
    assert_eq!(test.read(told), [true, false, false]);
    clock::pass(Duration::from_secs(1));
    assert_eq!(test.read(told), [true, true, true]);
}
