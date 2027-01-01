//! What the buttons say, and that no choice is out of reach.
use super::{detail, page_of, refusal, ticks};
use crate::ask::{
    deck::{Target, press::Press},
    test_support::{card, form, permission, with_card},
    test_table::Table,
};
use serde_json::json;

#[test]
fn every_choice_is_on_some_page() {
    assert_eq!(page_of(4, 4, 0), (0, 4));
    assert_eq!(page_of(4, 4, 7), (0, 4));
    for (count, fit) in [(5, 4), (9, 3), (64, 5), (3, 2)] {
        let pages = count_pages(count, fit);
        let shown = (0..pages)
            .flat_map(|page| {
                let (from, to) = page_of(count, fit, page);
                assert!(to - from < fit, "one row turns the page");
                from..to
            })
            .collect::<Vec<_>>();
        assert_eq!(shown, (0..count).collect::<Vec<_>>());
        assert_eq!(page_of(count, fit, pages), page_of(count, fit, 0));
    }
}

fn count_pages(count: usize, fit: usize) -> usize {
    count.div_ceil(fit - 1)
}

/// The deck only asks an agent to stop, and a refusal that lets it go on
/// says so.
#[test]
fn a_refusal_says_what_follows() {
    let permission = card(&permission(1, "ls"));
    let stop = permission.choice("stop").unwrap_or_else(|| panic!("stop"));
    assert_eq!(detail(stop, false, 0), "Asks the agent to stop");
    let main = card(&form(1, 1));
    let press = Press::Choice("stop".into());
    assert_eq!(refusal(&main, &press), "Cancel: asks the agent to stop");
    let subagent = with_card(&form(1, 1), |card| {
        card["choices"][1] = json!({"key": "decline", "n": null, "label":
            "No, carry on without it", "then": "goes_on", "style": "default", "grants": [],
            "text": "none"});
    });
    let press = Press::Choice("decline".into());
    assert_eq!(refusal(&card(&subagent), &press), "No, carry on without it");
}

/// An approval of lines nobody has seen says so at its button, whatever
/// was suggested.
#[test]
fn an_approval_counts_what_was_not_seen() {
    let card = card(&permission(1, "ls"));
    let choice = |key: &str| card.choice(key).unwrap_or_else(|| panic!("{key}"));
    assert!(detail(choice("allow"), false, 7).contains('7'));
    assert!(!detail(choice("stop"), false, 7).contains('7'));
}

/// Words in a set are drawn without the marks that would turn them around.
#[test]
fn words_in_a_set_are_drawn_clean() {
    let value = form(1, 2);
    let mut table = Table::new(&[(7, value.clone())]);
    table.write(Target::Ask(0), "a\u{202e}b");
    table.deck.write_for(Some(Target::Ask(0)));
    table.look();
    table.press(Press::Text);
    let shown = ticks(&card(&value), &table.deck.draft().answers());
    assert!(shown.contains("a<U+202E>b"), "{shown}");
}
