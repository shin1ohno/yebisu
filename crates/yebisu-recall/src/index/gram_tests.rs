use super::*;
use std::collections::HashSet;

const TEXT: &str =
    "the>error|>検索の結果が出たversionofthelayer\n|first>\nab>====================c\n";

fn keys(marked: &str, frequent: impl Fn(u32) -> bool) -> HashSet<u32> {
    let mut keys = HashSet::new();
    each(marked, &mut Vec::new(), &(0..=u32::MAX), frequent, |key| {
        keys.insert(key);
    });
    keys
}

/// Every phrase of a text asks for nothing that the text does not give, with
/// any choice of frequent grams.
#[test]
fn a_text_holds_what_its_phrases_want() {
    let choices: [fn(u32) -> bool; 4] = [
        |_| false,
        |_| true,
        |stem| stem % 2 == 0,
        |stem| stem % 5 == 0,
    ];
    for frequent in choices {
        let all = keys(TEXT, frequent);
        for text in TEXT.split(END) {
            let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
            for (number, from) in starts.iter().enumerate() {
                for to in starts[number + 1..].iter().chain([&text.len()]) {
                    let wanted = wanted(&text[*from..*to], frequent);
                    for key in wanted.grams.iter().chain(&wanted.signs) {
                        assert!(all.contains(key), "{}", &text[*from..*to]);
                    }
                    let has_letters = text[*from..*to].contains(|c| !is_mark(c));
                    assert_eq!(wanted.grams.is_empty(), !has_letters);
                }
            }
        }
    }
}

#[test]
fn nothing_is_indexed_across_an_end_or_as_a_sign() {
    let all = keys("ab>>cdef\ngh", |_| true);
    let has = |phrase: &str| {
        let wanted = wanted(phrase, |_| true);
        let has = |keys: &[u32]| keys.iter().all(|key| all.contains(key));
        (has(&wanted.grams), has(&wanted.signs))
    };
    assert!(has("abc").0 && has("gh").0 && !has("fg").0);
    for phrase in ["ab>c", "b>", ">c", ">>cd", "ab>>cdef"] {
        assert_eq!(has(phrase), (true, true), "{phrase}");
    }
    for phrase in ["a>b", "c>", "|c", "b|c", ">cde>", "ab>|cd"] {
        assert!(!has(phrase).1, "{phrase}");
    }
}

#[test]
fn rows_of_one_character_are_told_apart() {
    let row = |len: usize| format!("a{}b", "=".repeat(len));
    let all = keys(&row(40), |_| true);
    let is_there = |len: usize| {
        let wanted = wanted(&"=".repeat(len), |_| true);
        wanted.grams.iter().all(|key| all.contains(key))
    };
    assert!(is_there(3) && is_there(8) && is_there(40) && is_there(63));
    assert!(!is_there(64) && !is_there(65));
}

#[test]
fn the_first_grams_are_spread_over_the_phrase() {
    for len in 0..70 {
        let keys: Vec<u32> = (0..len).collect();
        let mut spread = spread(&keys);
        if len == 64 {
            assert_eq!(spread[..4], [0, 32, 16, 48]);
        }
        spread.sort_unstable();
        assert_eq!(spread, keys);
    }
}

/// Shares of the keys give together what all of them give, wherever they end.
#[test]
fn keys_can_be_asked_for_in_shares() {
    let ask = |keys| {
        let mut found = Vec::new();
        each(
            TEXT,
            &mut Vec::new(),
            &keys,
            |_| true,
            |key| found.push(key),
        );
        assert!(found.iter().all(|key| keys.contains(key)));
        found.sort_unstable();
        found
    };
    let all = ask(0..=u32::MAX);
    let middle = all[all.len() / 2];
    let parts = [ask(0..=77), ask(78..=middle), ask(middle + 1..=u32::MAX)];
    assert_eq!(parts.concat(), all);
}
