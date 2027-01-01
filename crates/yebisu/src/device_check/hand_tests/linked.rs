//! A session of gestures that know of each other, with breaks at places that a seed
//! chooses (`interrupted`): a chain, a cycle of each kind, an answer that is kept for
//! later and a word for each attempt. Wherever the owner stops, repeats, skips or closes
//! the app, everything has passed in the end and the owner has his settings back.
//! `YEBISU_HAND_SEED=7 cargo test -p yebisu hand_tests::linked` plays another one.
use super::{
    alone::alone,
    interrupted::{hour, seed},
    session::{Hand, Player},
};
use gpui::TestAppContext;
use serde_json::{Value, json};
use yebisu_check::{
    catalog::{Catalog, Gesture},
    result::Status,
};

/// So many moves of the hand lie at most before a break: these gestures are short.
const BREAKS: usize = 14;
const LINE: &str = "alpha beta gamma";

fn types(id: &str, text: &str, more: Value) -> Value {
    let mut gesture = json!({"id": id, "stage": "s", "title": id, "steps": ["打つ"], "seconds": 20,
        "text": text, "prepare": [{"do": "open", "host": "h1"}],
        "claims": [{"items": [format!("i/{id}")], "say": id, "source": "hand",
            "checks": [{"check": "receives", "stream": text}]}]});
    for (name, value) in more.as_object().into_iter().flatten() {
        gesture[name] = value.clone();
    }
    gesture
}

/// Arrows and a chord under every combination of two settings, one key held.
fn keys() -> Value {
    json!({"id": "keys", "stage": "s", "title": "keys", "steps": ["押す"], "seconds": 30,
        "prepare": [{"do": "open", "host": "h1"}],
        "cycle": {"host": "h1",
            "vary": [{"option": "key_reports", "values": [false, true]},
                {"option": "command_key", "values": ["local", "ctrl"]}],
            "before": [{"acts": [{"do": "copy_text", "text": "clip"}]}],
            "keys": [
                {"press": "up", "gives": [
                    {"when": {"key_reports": true}, "input": "<up><up:up>"}, {"input": "<up>"}]},
                {"press": "right", "in": {"key_reports": true, "command_key": "local"}, "repeats": 5,
                    "gives": [{"input": "<right>{repeats}<right:up>"}]},
                {"press": "ctrl-g", "in": {"key_reports": false}, "gives": [{"input": "<ctrl-g>"}]}]},
        "claims": [
            {"items": ["i/up"], "say": "up", "source": "hand", "checks": [{"check": "key_cycle", "press": "up"}]},
            {"items": ["i/held"], "say": "right", "source": "hand", "checks": [{"check": "key_cycle", "press": "right"}]},
            {"items": ["i/chord"], "say": "ctrl-g", "source": "hand", "checks": [{"check": "key_cycle", "press": "ctrl-g"}]}]})
}

/// Two texts from mark to mark with the pointer, each copied with a chord.
fn texts() -> Value {
    let target = |name: &str, from: u16, to: u16| {
        json!({"name": name, "by": "trackpad", "block": LINE, "from": {"column": from}, "to": {"column": to},
            "ends": {"is": "copied"}})
    };
    let claim = |name: &str| {
        json!({"items": [format!("i/{name}")], "say": name, "source": "hand", "checks": [
            {"check": "in_round", "round": name, "checks": [
                {"check": "selects", "pointer": "trackpad", "block": LINE, "clipboard": "lines"}]}]})
    };
    json!({"id": "texts", "stage": "s", "title": "texts", "steps": ["なぞる"], "seconds": 30,
        // An owner may have them otherwise.
        "prepare": [{"do": "open", "host": "h1"}, {"do": "set", "option": "copy_on_select", "value": false},
            {"do": "set", "option": "drag_select", "value": true},
            {"do": "set", "option": "command_key", "value": "local"},
            {"do": "set", "option": "terminal_priority", "value": false},
            // The edit bar comes over the first rows.
            {"do": "print", "host": "h1", "text": "\n\n\n\n"}, {"do": "print", "host": "h1", "text": LINE}],
        "cycle": {"host": "h1", "targets": [target("first", 0, 4), target("second", 6, 9)]},
        "claims": [claim("first"), claim("second")]})
}

/// The controls of the settings sheet: the hand changes what the owner had.
fn words() -> Value {
    let word = |name: &str, other: bool| {
        let part = format!("setting:density-{name}");
        json!({"name": name, "say": name, "before": [{"do": "set", "option": "compact", "value": other}],
            "hand": {"is": "touched", "pointer": "finger", "on": part, "phase": "ended"},
            "done": {"is": "drawn", "part": part, "on": true}})
    };
    let claim = |name: &str, value: bool| {
        json!({"items": [format!("i/{name}")], "say": name, "source": "hand", "checks": [
            {"check": "in_round", "round": name, "checks": [
                {"check": "is", "fact": {"screen": "mode.options.compact"}, "value": value,
                    "given": {"is": "touched", "phase": "ended"}}]}]})
    };
    json!({"id": "words", "stage": "s", "title": "words", "steps": ["カードに出る名前をタップする"], "seconds": 30,
        "prepare": [{"do": "open", "host": "h1"}, {"do": "run", "command": "settings"}],
        "cycle": {"host": "h1", "asks": [word("Regular", true), word("Compact", false)]},
        "claims": [claim("Regular", false), claim("Compact", true)]})
}

fn catalog() -> Catalog {
    let later = json!([{"items": ["i/later"], "say": "later", "source": "hand",
        "only_if": [
            {"check": "is", "fact": {"kept": "ask/seen"}, "value": "yes", "given": {"is": "start"}},
            {"check": "is", "fact": {"kept": "one/typed"}, "value": "pass", "given": {"is": "start"}}],
        "checks": [{"check": "receives", "stream": "d"}]}]);
    let asks = json!({
        "questions": [{"id": "look", "ask": "見えましたか", "choices": [
            {"id": "yes", "label": "はい"}, {"id": "no", "label": "いいえ"}]}],
        "keeps": [{"name": "seen", "what": {"question": "look"}}],
        "claims": [{"items": ["i/ask"], "say": "ask", "source": "eye", "checks": [
            {"check": "receives", "stream": "c"}, {"check": "answer", "question": "look", "is": ["yes"]}]}]});
    let gestures = json!([
        types(
            "one",
            "one",
            json!({"keeps": [{"name": "typed", "what": {"item": "i/one"}}]})
        ),
        types("two", "two", json!({"goes_on": true})),
        types("three", "three", json!({"goes_on": true})),
        types("word", "{word}", json!({"words": ["ka", "ki", "ku"]})),
        keys(),
        types("ask", "c", asks),
        texts(),
        words(),
        types("later", "d", json!({"claims": later})),
    ]);
    let text = json!({"id": "linked", "gestures": gestures,
        "stages": [{"id": "s", "title": "s", "setup": ["用意する"]}]});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

/// What the card says now: a chain behind a failure finds the host as it was opened.
fn plays(hand: &mut Hand<'_>, gesture: &Gesture) {
    match gesture.id.as_str() {
        "keys" | "words" => {
            hand.cycle(|_, name| panic!("the card says what to do for {name}"));
        }
        "texts" => {
            hand.cycle(|ipad, _| {
                ipad.chord("cmd-c", 66);
            });
        }
        id => {
            let text = gesture.text.clone().unwrap_or_default();
            hand.ipad.type_text(&text);
            if id == "ask" {
                hand.ipad.until(|ipad| ipad.last_row().ends_with('c'));
                hand.answer("look", "yes");
            }
        }
    }
}

macro_rules! sessions {
    ($($test:ident: $seed:literal,)*) => {
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                if alone(concat!(module_path!(), "::", stringify!($test))) {
                    hour(seed($seed), BREAKS, catalog(), plays, cx);
                }
            }
        )*
    };
}

sessions! {
    chains_and_cycles_outlive_every_break: 1,
    so_they_do_with_an_owner_who_changed_every_setting: 2,
}

/// Nobody breaks off.
#[gpui::test]
fn a_session_of_linked_gestures(cx: &mut TestAppContext) {
    if !alone(concat!(module_path!(), "::a_session_of_linked_gestures")) {
        return;
    }
    let mut hand = Hand::begin(catalog(), Player::default(), cx);
    while let Some(gesture) = hand.turn() {
        plays(&mut hand, &gesture);
        hand.close(&gesture);
    }
    let results = hand.results();
    let open: Vec<_> = results
        .claims
        .iter()
        .filter(|claim| claim.status != Status::Pass)
        .collect();
    assert!(open.is_empty(), "{open:#?}\n{}", results.log());
}
