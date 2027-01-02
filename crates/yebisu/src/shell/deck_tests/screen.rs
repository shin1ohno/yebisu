//! What the screen shows of a card, and what counts as seen.
use super::*;
use crate::ask::test_support::with_question;

/// The last line of a command that is one row is below the edge.
#[gpui::test]
fn a_row_cut_by_the_edge_is_not_seen(cx: &mut TestAppContext) {
    let words = ["word"; 78].join(" ");
    let command = format!("echo {words}");
    assert!(command.len() <= 400, "one row");
    let mut test = connected(cx, "default", &[(3, permission(1, &command))]);
    // From the first frame on: what a wider window showed was seen.
    test.cx.simulate_resize(size(px(375.), px(700.)));
    test.open_with(1);
    test.keys("1");
    let armed = |test: &mut Test<'_>| {
        test.read(|this| {
            let armed = this.shell.deck.deck.armed(clock::now());
            armed.map(|armed| armed.caution)
        })
    };
    assert_eq!(armed(&mut test), Some(Caution::NotSeen(1)));
    for _ in 0..8 {
        test.keys("space");
    }
    test.pass();
    test.keys("1");
    assert_eq!(armed(&mut test), None);
    assert_eq!(test.sent(1)[0]["answer"], json!({"choice": "allow"}));
}

/// The owner sees which host asks, and every warning is one press away.
#[gpui::test]
fn a_narrow_window_names_the_host_and_opens_the_warnings(cx: &mut TestAppContext) {
    let warned = with_question(&permission(1, "make"), |question| {
        question["warnings"] = json!([
            {"code": "other_directory", "path": "/home/dev/work/orders-legacy/services/api"},
            {"code": "outside_project", "path": "/etc/hosts"}]);
        question["terminal_text"] =
            "make\n\nThis command may reach the network\n\nDo you want to proceed?\n1. Yes".into();
    });
    let card = crate::ask::test_support::card(&warned);
    let alerts = decision::alerts(&card);
    assert_eq!(alerts.len(), 3);
    assert!(
        alerts[0].contains("may reach the network"),
        "the terminal's warning first: {alerts:?}"
    );
    let mut test = connected(cx, "default", &[(3, warned)]);
    test.open();
    test.cx.simulate_resize(size(px(375.), px(700.)));
    test.open_with(1);
    assert!(test.drawn("answer-deck-who"));
    let host = test.read(|this| {
        let item = this.shell.deck.deck.current().cloned();
        item.map(|item| this.deck_where(&item))
    });
    let host = host.unwrap_or_default();
    assert!(host.starts_with("pro-dev"), "{host}");
    assert!(!test.drawn("answer-deck-message"));
    test.click("answer-deck-alerts");
    assert!(test.drawn("answer-deck-message"));
    test.keys("escape");
    assert!(!test.drawn("answer-deck-message"));
}

/// Another question of a set opens on its first page.
#[gpui::test]
fn the_next_question_begins_with_its_first_options(cx: &mut TestAppContext) {
    let many = with_question(&form(1, 2), |question| {
        for ask in 0..2 {
            let option = question["asks"][ask]["options"][0].clone();
            let options = (1..=14).map(|number| {
                let mut option = option.clone();
                option["label"] = format!("Option {number}").into();
                option
            });
            question["asks"][ask]["options"] = options.collect::<Vec<_>>().into();
        }
    });
    let mut test = connected(cx, "default", &[(3, many)]);
    test.open_with(1);
    test.click("answer-deck-more");
    test.pass();
    let page = |test: &mut Test<'_>| test.read(|this| Some(this.shell.deck.deck.page()));
    assert_eq!(page(&mut test), Some(1));
    test.keys("9");
    assert_eq!(test.read(|this| this.shell.deck.deck.draft().active), 1);
    assert_eq!(page(&mut test), Some(0));
}

/// The suggestion's headline stands whole in its box, and a long label whole
/// in the row that confirms it, in every class.
#[gpui::test]
fn the_suggestion_and_the_second_step_fit_their_places(cx: &mut TestAppContext) {
    let value = permission(1, "npm test");
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, recommend(&value, "stop", "high"));
    for (width, height) in [
        (1366., 1024.),
        (1133., 744.),
        (834., 1194.),
        (507., 1024.),
        (375., 700.),
    ] {
        test.cx.simulate_resize(size(px(width), px(height)));
        test.pass();
        // The row that confirms takes the box's place in a narrow window.
        for (arms, part, place) in [
            (false, "answer-deck-headline", "answer-deck-recommendation"),
            (true, "answer-deck-confirm", "answer-deck-confirm-row"),
        ] {
            if arms {
                test.keys("2");
                test.cx.run_until_parked();
            }
            let bounds = test.cx.debug_bounds(part).zip(test.cx.debug_bounds(place));
            let (part_at, place_at) = bounds.unwrap_or_else(|| panic!("{part} at {width}"));
            assert!(
                part_at.top() >= place_at.top()
                    && part_at.bottom() <= place_at.bottom()
                    && part_at.left() >= place_at.left()
                    && part_at.right() <= place_at.right(),
                "{part} at {width}x{height}: {part_at:?} in {place_at:?}"
            );
        }
        test.keys("escape");
    }
}

/// What one press sends stands on the screen in full; else a second step
/// spells it out. In real text at real widths.
#[gpui::test]
fn no_cut_answer_goes_out_with_one_press(cx: &mut TestAppContext) {
    const DROP: &str = "Migrate the production database to Postgres and then drop the old tables";
    const KEEP: &str = "Migrate the production database to Postgres and then keep the old tables";
    let long = with_question(&form(1, 1), |question| {
        question["asks"][0]["options"][0]["label"] = DROP.into();
        question["asks"][0]["options"][1]["label"] = KEEP.into();
    });
    let mut first = recommend(&long, "answer", "low");
    first["answers"] = json!([{"options": [0], "text": ""}]);
    let mut test = connected(cx, "default", &[(3, long)]);
    test.open_with(1);
    test.recommend(3, first);
    test.resize(375., 700.);
    for key in ["enter", "1", "2"] {
        test.slowly(key);
        assert_eq!(test.held(), 0, "{key}");
        assert!(test.spelled(), "{key}");
        test.slowly("escape");
        assert!(!test.spelled());
    }
    test.slowly("1 space space space");
    test.keys("enter");
    let answer = test.sent(1)[0]["answer"].clone();
    assert_eq!(answer["answers"][0]["options"], json!([0]));
}

/// A digit of a button on another page, and the rules of a lasting choice.
#[gpui::test]
fn what_is_on_no_button_is_spelled_out(cx: &mut TestAppContext) {
    let many = with_question(&form(1, 1), |question| {
        let option = question["asks"][0]["options"][0].clone();
        let options = (1..=8).map(|number| {
            let mut option = option.clone();
            option["label"] = format!("Option {number}").into();
            option
        });
        question["asks"][0]["options"] = options.collect::<Vec<_>>().into();
    });
    let lasting = with_card(&permission(2, "npm run build"), |card| {
        card["choices"][1]["grants"] = json!([
            "Bash(npm run build:*) in this project",
            "Bash(git push:*) in this project"
        ]);
    });
    let mut test = connected(cx, "default", &[(3, many), (4, lasting)]);
    test.open_with(2);
    test.resize(375., 700.);
    test.slowly("8");
    assert!(test.spelled() && test.held() == 0);
    test.slowly("enter");
    assert_eq!(test.command(), "npm run build");
    test.reads();
    test.slowly("2");
    assert!(test.spelled(), "its button cuts the second rule");
    test.slowly("enter");
    let written = test.sent(2);
    assert_eq!(written[0]["answer"]["answers"][0]["options"], json!([7]));
    assert_eq!(written[1]["answer"]["choice"], "always");
}

/// Ticks that do not fit the button that sends them.
#[gpui::test]
fn a_set_that_does_not_fit_its_button_is_spelled_out(cx: &mut TestAppContext) {
    let set = with_question(&form(1, 2), |question| {
        let ask = question["asks"][0].clone();
        let asks = (1..=4).map(|number| {
            let mut ask = ask.clone();
            ask["options"][0]["label"] =
                format!("Keep the present behaviour of part {number}").into();
            ask["options"][1]["label"] = format!("Delete part {number} and its stored data").into();
            ask
        });
        question["asks"] = asks.collect::<Vec<_>>().into();
    });
    let mut made = recommend(&set, "answer", "low");
    let tick = |option: usize| json!({"options": [option], "text": ""});
    made["answers"] = json!([tick(0), tick(0), tick(0), tick(1)]);
    for (width, height) in [(1366., 1024.), (834., 1194.), (375., 700.)] {
        let mut test = connected(cx, "default", &[(3, set.clone())]);
        test.open_with(1);
        test.recommend(3, made.clone());
        test.resize(width, height);
        test.slowly("enter");
        assert_eq!(test.held(), 0, "{width}");
        assert!(test.spelled(), "{width}");
        // All of it is read before Return sends it.
        for _ in 0..6 {
            test.keys("space");
        }
        test.pass();
        test.keys("enter");
        assert_eq!(test.held(), 1, "{width}");
    }
}

/// A small iPad in landscape, without and with the bar below its screen: the
/// usual question, three options with a description and the refusal, needs no
/// second page. Its buttons stay where they are while the card does.
#[gpui::test]
fn three_described_options_stand_on_one_page(cx: &mut TestAppContext) {
    let question = |options: &[&str]| {
        let mut ask = sets::ask("How are empty notes shown?", false, options);
        for option in ask["options"].as_array_mut().into_iter().flatten() {
            option["description"] = "One line for all of them, and two golden files change".into();
        }
        sets::set(&[ask])
    };
    let names = ["1", "2", "3", "4"].map(|number| {
        let name = format!("answer-deck-choice-{number}");
        &*Box::leak(name.into_boxed_str())
    });
    let value = question(&["One line", "A new line", "Nothing"]);
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    for height in [744., 724.] {
        test.resize(1133., height);
        assert!(!test.drawn("answer-deck-more"), "{height}");
        let places = |test: &mut Test<'_>| {
            names.map(|name| {
                let place = test.cx.debug_bounds(name);
                place.unwrap_or_else(|| panic!("{name} at {height}"))
            })
        };
        let before = places(&mut test);
        // The label and both lines of the description.
        assert!(before.iter().all(|one| one.size.height >= px(64.)));
        let above = test.cx.debug_bounds("answer-deck-confirm-row");
        let above = above.unwrap_or_else(|| panic!("no row"));
        assert!(above.bottom() <= before[0].top(), "{height}");
        let area = test.cx.debug_bounds("answer-deck-decision");
        let area = area.unwrap_or_else(|| panic!("no area"));
        assert!(before[3].bottom() <= area.bottom(), "{height}");
        if height > 730. {
            let mut made = recommend(&value, "answer", "low");
            made["answers"] = json!([{"options": [1], "text": ""}]);
            test.recommend(3, made);
            assert_eq!(places(&mut test), before);
        }
    }
    // One more is one more on the page, and where there is room they are as
    // high as ever.
    test.slot(4, question(&["One line", "A new line", "Nothing", "Ask"]));
    test.wait("the other", |this| this.answer_deck_waiting() == 2);
    test.slowly("right");
    assert!(test.drawn("answer-deck-more") && test.drawn(names[2]));
    test.resize(1366., 1024.);
    let high = test.cx.debug_bounds(names[3]);
    assert_eq!(high.map(|one| one.size.height), Some(px(72.)));
}
