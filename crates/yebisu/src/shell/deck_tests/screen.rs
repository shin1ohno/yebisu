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
    test.open();
    test.cx.simulate_resize(size(px(375.), px(700.)));
    test.open_with(1);
    test.keys("1");
    let armed = |test: &mut Test<'_>| {
        test.read(|this| {
            let armed = this.shell.deck.deck.armed(Instant::now());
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
    let page = |test: &mut Test<'_>| {
        test.read(|this| this.shell.deck.visit.as_ref().map(|visit| visit.page))
    };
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
        test.keys("2");
        test.cx.run_until_parked();
        for (part, place) in [
            ("answer-deck-headline", "answer-deck-recommendation"),
            ("answer-deck-confirm", "answer-deck-confirm-row"),
        ] {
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
    }
}
