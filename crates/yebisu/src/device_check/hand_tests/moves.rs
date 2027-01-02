//! The hand's moves on a small catalog: what a finger, a pointer, a keyboard and a
//! trip to the Home Screen look like in the record, so that a play can rely on them.
use super::{
    Player,
    alone::alone,
    glass::Soft,
    ipad::Ipad,
    session::{Hand, Results},
};
use gpui::TestAppContext;
use serde_json::{Value, json};
use yebisu_check::{catalog::Catalog, result::Status};

const LINE: &str = "alpha beta gamma";

fn gesture(id: &str, prepare: Value, checks: Value) -> Value {
    json!({"id": id, "stage": "s", "title": id, "steps": ["する"], "seconds": 20,
        "prepare": prepare,
        "claims": [{"items": [format!("i/{id}")], "say": "x", "source": "hand", "checks": checks}]})
}

fn seen(what: Value) -> Value {
    json!({"check": "seen", "what": what, "times": {"at_least": 1}})
}

/// One gesture, played by `plays`.
#[track_caller]
fn plays(gesture: Value, cx: &mut TestAppContext, plays: impl FnOnce(&mut Hand<'_>)) {
    let text = json!({"id": "moves", "gestures": [gesture],
        "stages": [{"id": "s", "title": "s", "setup": []}]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let mut hand = Hand::begin(catalog, Player::default(), cx);
    let turn = hand.turn().unwrap_or_else(|| panic!("no turn"));
    plays(&mut hand);
    hand.close(&turn);
    passed(&hand.results());
}

#[track_caller]
fn passed(results: &Results) {
    let open: Vec<_> = results
        .claims
        .iter()
        .filter(|claim| claim.status != Status::Pass)
        .map(|claim| (&claim.items, claim.status, &claim.why))
        .collect();
    assert!(
        open.is_empty() && !results.claims.is_empty(),
        "{open:#?}\n{}",
        results.log()
    );
}

fn printed() -> Value {
    json!([{"do": "open", "host": "h1"}, {"do": "print", "host": "h1", "text": LINE}])
}

#[gpui::test]
fn a_pointer_drags_hovers_and_clicks(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_pointer_drags_hovers_and_clicks"
    )) {
        return;
    }
    let touched = |more: Value| {
        let mut what = json!({"is": "touched", "pointer": "trackpad"});
        for (name, value) in more.as_object().into_iter().flatten() {
            what[name] = value.clone();
        }
        seen(what)
    };
    let checks = json!([
        seen(json!({"is": "dragged", "pointer": "trackpad", "on": "text:beta", "at_least": 20.0})),
        touched(json!({"phase": "hover", "on": "text:gamma"})),
        touched(json!({"phase": "began", "on": "text:alpha", "button": "secondary"})),
        seen(json!({"is": "dragged", "pointer": "trackpad", "at_least": 100.0})),
    ]);
    plays(gesture("pointer", printed(), checks), cx, |hand| {
        let ipad = &mut hand.ipad;
        let (from, to) = ipad.text("beta");
        ipad.pointer_drag(&[from, to]);
        let (alpha, _) = ipad.text("alpha");
        let (gamma, far) = ipad.text("gamma");
        ipad.hover(gamma);
        ipad.secondary_click(alpha);
        ipad.click(far);
        ipad.pointer_scroll(far, 1.);
        ipad.pointer_drag(&[alpha, far]);
    });
}

#[gpui::test]
fn a_finger_holds_and_drags(cx: &mut TestAppContext) {
    if !alone(concat!(module_path!(), "::a_finger_holds_and_drags")) {
        return;
    }
    let checks = json!([
        seen(json!({"is": "dragged", "pointer": "finger", "on": "text:beta", "at_least": 20.0})),
        seen(json!({"is": "menu", "name": "edit_bar", "picked": "Copy"})),
        seen(json!({"is": "copied", "text": "beta gamma", "own": true})),
        seen(json!({"is": "dragged", "pointer": "finger", "at_least": 50.0, "within": 400})),
    ]);
    plays(gesture("finger", printed(), checks), cx, |hand| {
        let (from, _) = hand.ipad.text("beta");
        let (_, to) = hand.ipad.text("gamma");
        hand.ipad.hold_and_drag(&[from, to]);
        let copy = hand.ipad.cx.debug_bounds("edit-bar-copy");
        let copy = copy.unwrap_or_else(|| panic!("no edit bar"));
        hand.ipad.touch(copy.center());
        hand.ipad.wait(200);
        hand.ipad.finger_drag(&[from, to]);
    });
}

/// Every round of the cycle, a chord with its signs, and a key that is held until it
/// repeated.
#[gpui::test]
fn a_cycle_is_played_to_its_end(cx: &mut TestAppContext) {
    if !alone(concat!(module_path!(), "::a_cycle_is_played_to_its_end")) {
        return;
    }
    let mut gesture = gesture(
        "cycle",
        json!([{"do": "open", "host": "h1"}]),
        json!([{"check": "key_cycle"}]),
    );
    gesture["cycle"] = json!({"host": "h1",
        "vary": [{"option": "key_reports", "values": [false, true]}],
        "keys": [
            {"press": "up", "gives": [
                {"when": {"key_reports": true}, "input": "<up><up:up>"}, {"input": "<up>"}]},
            {"press": "down", "repeats": 5, "in": {"key_reports": true},
                "gives": [{"input": "<down>{repeats}<down:up>"}]},
            {"press": "ctrl-g", "in": {"key_reports": false}, "gives": [{"input": "<ctrl-g>"}]}]});
    plays(gesture, cx, |hand| {
        assert_eq!(hand.cycle(|_, name| panic!("{name} is a key")), 4);
    });
}

/// The controls of a sheet by name, and a word that is no control.
#[gpui::test]
fn a_cycle_touches_what_the_card_names(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_cycle_touches_what_the_card_names"
    )) {
        return;
    }
    let control = |name: &str, say: &str, part: &str| {
        json!({"name": name, "say": say,
            "hand": {"is": "touched", "pointer": "finger", "on": part, "phase": "ended"},
            "done": {"is": "drawn", "part": part, "on": true}})
    };
    let chosen = |name: &str, value: bool| {
        json!({"check": "in_round", "round": name, "checks": [
            {"check": "is", "fact": {"screen": "mode.options.compact"}, "value": value,
                "given": {"is": "touched", "phase": "ended"}}]})
    };
    let mut gesture = gesture(
        "asks",
        json!([{"do": "open", "host": "h1"}, {"do": "set", "option": "compact", "value": false},
            {"do": "run", "command": "settings"}]),
        json!([
            chosen("compact", true),
            chosen("regular", false),
            seen(json!({"is": "lifecycle", "phase": "background"}))
        ]),
    );
    gesture["cycle"] = json!({"host": "h1", "asks": [
        control("compact", "Compact", "setting:density-Compact"),
        control("regular", "Regular", "setting:density-Regular"),
        {"name": "home", "say": "ホーム", "hand": {"is": "lifecycle", "phase": "background"},
            "done": {"is": "lifecycle", "phase": "active"}}]});
    gesture["hints"] =
        json!([{"say": "ホームに出ます。", "until": {"is": "lifecycle", "phase": "background"}}]);
    plays(gesture, cx, |hand| {
        assert!(hand.card_says("ホームに出ます。"));
        let rounds = hand.cycle(|ipad, name| {
            assert_eq!(name, "home");
            ipad.leave();
            ipad.idle(3000);
            ipad.come_back();
            ipad.wait(500);
        });
        assert_eq!(rounds, 3);
        assert!(!hand.card_says("ホームに出ます。"));
    });
}

#[gpui::test]
fn the_software_keyboard_comes_and_goes(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::the_software_keyboard_comes_and_goes"
    )) {
        return;
    }
    let placed = |placement: &str| seen(json!({"is": "keyboard", "placement": placement}));
    let checks = json!([
        seen(json!({"is": "keyboard", "placement": "docked", "high": 300.0})),
        placed("floating"),
        placed("split"),
        seen(json!({"is": "keyboard", "hardware": true})),
    ]);
    let start = json!([{"do": "open", "host": "h1"}]);
    plays(gesture("soft", start, checks), cx, |hand| {
        for soft in [
            Soft::Docked(400.),
            Soft::Floating,
            Soft::Undocked,
            Soft::Hardware,
            Soft::Hidden,
        ] {
            hand.ipad.soft_keyboard(soft);
        }
    });
}

/// The row above UIKit's keyboard, of which GPUI hears nothing, and a Pencil, which GPUI
/// takes for a finger.
#[gpui::test]
fn a_key_of_the_row_is_pulled_and_a_pencil_touches(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_key_of_the_row_is_pulled_and_a_pencil_touches"
    )) {
        return;
    }
    let arrows = json!({"is": "touched", "pointer": "finger", "on": "key_row:arrows",
        "phase": "began", "within": 12.0});
    let checks = json!([
        seen(arrows.clone()),
        seen(json!({"is": "dragged", "on": "key_row:arrows", "at_least": 40.0})),
        seen(json!({"is": "lasted", "from": arrows, "at_least": 1800,
            "to": {"is": "touched", "phase": "ended"}})),
        seen(json!({"is": "touched", "pointer": "pencil", "on": "terminal"})),
        {"check": "seen", "times": {"exactly": 1},
            "what": {"is": "touched", "pointer": "finger", "phase": "ended"}},
    ]);
    plays(gesture("row", printed(), checks), cx, |hand| {
        hand.ipad.key_row(400., &["esc", "ctrl", "arrows"]);
        hand.ipad.pull_key("arrows", 1000, 60.);
        let (at, _) = hand.ipad.text("beta");
        hand.ipad.pencil(at);
    });
}

/// A trip to the lock screen is told from one to the Home Screen, and what the iPad's
/// Wi-Fi does can be the condition of a claim. The host comes back when the hand typed
/// its third letter, and not before.
#[gpui::test]
fn the_ipad_is_locked_and_loses_its_wifi(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::the_ipad_is_locked_and_loses_its_wifi"
    )) {
        return;
    }
    let fact = |key: &str, value: bool| json!({"is": "screen", "key": key, "value": value});
    let third = || json!({"is": "nth", "n": 3, "of": {"is": "any_key", "origin": "hardware", "phase": "down"}});
    let back = json!({"is": "lasted", "from": {"is": "lifecycle", "phase": "background"},
        "to": {"is": "lifecycle", "phase": "active"}, "at_least": 20_000});
    let mut gesture = gesture(
        "lock",
        json!([{"do": "open", "host": "h1"}, {"do": "call_back", "after_ms": 25_000},
            {"do": "set", "option": "return_policy", "value": "automatic"}]),
        json!([seen(json!({"is": "after", "first": third(),
            "then": {"is": "link", "host": "h1", "state": "connected"}}))]),
    );
    let gone = json!({"is": "lifecycle", "phase": "background"});
    gesture["cues"] = json!([
        {"when": gone, "act": {"do": "drop", "host": "h1"}},
        {"when": gone, "act": {"do": "fault", "host": "h1", "kind": {"slow_dial": 60_000}}},
        {"when": gone, "act": {"do": "restore", "host": "h1"}},
        {"when": third(), "act": {"do": "let_go", "host": "h1"}}]);
    gesture["claims"][0]["only_if"] = json!([
        seen(fact("system.locked", true)),
        seen(back),
        seen(
            json!({"is": "after", "first": fact("system.wifi", false), "then": fact("system.wifi", true)})
        ),
    ]);
    plays(gesture, cx, |hand| {
        hand.ipad.lock(27_000);
        let connected = |ipad: &mut Ipad<'_>| ipad.app(|this, _, _| this.terminal.live.connected);
        for letter in ["k", "a", "o"] {
            assert!(!connected(&mut hand.ipad), "before {letter}");
            hand.ipad.tap_key(letter);
        }
        hand.ipad.must("the host is back", connected);
        hand.ipad.wifi(false);
        hand.ipad.wifi(true);
        hand.ipad.wait(1000);
    });
}

/// yebisu's own chords are those of the iPad, also where the test runs on another system.
#[gpui::test]
fn a_chord_of_the_ipad_runs_its_command(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_chord_of_the_ipad_runs_its_command"
    )) {
        return;
    }
    let start = json!([{"do": "open", "host": "h1"}, {"do": "set", "option": "command_key", "value": "local"}]);
    let checks = json!([
        {"check": "follows", "first": {"is": "key", "chord": "cmd-f", "origin": "hardware", "phase": "down"},
            "then": {"is": "screen", "key": "find.open", "value": true}},
        {"check": "receives_nothing", "given": {"is": "start"}},
    ]);
    plays(gesture("find", start, checks), cx, |hand| {
        hand.ipad.chord("cmd-f", 66);
    });
}
