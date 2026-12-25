//! Cases whose result at 2c5fd08 is known from its own tests or its code.
use super::{Legacy, trace};
use crate::{
    app::App,
    sim::{Event, Sim},
    uikit::Timing,
    web::step,
};
use yebisu_input::{Item, Phase};

/// Applies `steps` and returns what arrived in terminals, as `pane:what`.
fn run(steps: &str) -> (Vec<String>, Sim<Legacy>) {
    run_at(Timing::AtOnce, steps)
}

fn run_at(timing: Timing, steps: &str) -> (Vec<String>, Sim<Legacy>) {
    let mut sim = Sim::<Legacy>::new(App::default(), timing);
    let mut arrived = Vec::new();
    for word in steps.split_whitespace() {
        let Some(step) = step(word) else {
            panic!("no step {word}");
        };
        assert!(sim.steps().contains(&step), "{word} is not offered");
        for event in sim.apply(step) {
            if let Event::Arrived(term, item) = event {
                let what = match item {
                    Item::Text(text) => text,
                    Item::Key(stroke, Phase::Press) => format!("<{}>", stroke.key),
                    Item::Key(stroke, phase) => format!("<{} {phase:?}>", stroke.key),
                    Item::Paste(_) => "<paste>".into(),
                };
                arrived.push(format!("{:?}:{what}", term.name));
            }
        }
    }
    (arrived, sim)
}

fn arrived(steps: &str) -> Vec<String> {
    run(steps).0
}

#[test]
fn a_letter_arrives_once() {
    assert_eq!(arrived("press:letter lift:letter"), ["A:1"]);
    assert_eq!(arrived("soft-letter soft-return"), ["A:1", "A:<enter>"]);
}

/// find/regression_tests.rs d2, d5: the closing Escape stays with the UI and
/// the terminal types again without a tap.
#[test]
fn escape_closes_find_and_the_next_letter_reaches_the_terminal() {
    assert_eq!(
        arrived(
            "press:open:find lift:open:find press:letter lift:letter press:escape repeat lift:escape press:letter"
        ),
        ["A:1"]
    );
}

/// O-3 of the field notes: Settings does not know of an open Find bar.
#[test]
fn settings_closed_over_find_leaves_the_focus_nowhere() {
    let (arrived, sim) = run("open:find open:settings close press:letter lift:letter press:escape");
    assert!(arrived.is_empty());
    assert_eq!(sim.app.open.len(), 1, "Find is still drawn");
    let state = trace::state(&sim).join(" ");
    assert!(state.contains("focus: app"), "{state}");
}

/// board.rs and terminal_controls.rs:191-215: what is typed while a switch
/// is on its way reaches no terminal, now or later.
#[test]
fn typing_during_a_switch_is_dropped() {
    assert_eq!(
        arrived("switch-tab:B press:letter lift:letter answer acquire press:letter"),
        ["B:1"]
    );
}

/// input_hold_tests.rs: a composition a new frame cut off fences the text
/// until the text view was replaced.
#[test]
fn a_cut_composition_fences_until_the_view_is_replaced() {
    let cut = "switch-source press:letter lift:letter remote-focus:B";
    let (_, sim) = run(cut);
    assert!(sim.input.input().requires_gesture());
    // A refused mark hardens the fence; the release of its key asks for the
    // new view, and only then does a composition get through.
    let (arrived, sim) = run(&format!(
        "{cut} press:letter lift:letter turn press:letter lift:letter accept"
    ));
    assert_eq!(arrived, ["B:1"]);
    assert!(!sim.input.input().requires_gesture());
}

/// native_retirement.rs:213-219: the SDK refuses while a key is held, and
/// the closing press of the palette is held.
#[test]
fn letters_typed_before_the_palette_key_is_up_are_lost() {
    assert_eq!(
        arrived("open:palette press:escape press:letter lift:escape lift:letter turn press:letter"),
        ["A:1"]
    );
}

/// handoff.rs:91-104: a cancelled paste takes what waits behind it along.
#[test]
fn input_behind_a_cancelled_paste_is_dropped() {
    assert_eq!(
        arrived("press:paste lift:paste press:letter lift:letter paste-ready"),
        ["A:<paste>", "A:1"]
    );
    assert!(
        arrived("press:paste lift:paste press:letter lift:letter remote-focus:B paste-ready")
            .is_empty()
    );
}

/// rename_tests: a name that could not be sent holds the terminal until it
/// is tapped (#270).
#[test]
fn a_failed_rename_holds_typing_until_a_tap() {
    // A name nobody changed sends nothing, so nothing is held.
    assert_eq!(
        arrived(
            "open:rename turn drop press:return lift:return turn redial frame acquire press:letter"
        ),
        ["A:1"]
    );
    let failed = "open:rename turn press:letter lift:letter drop press:return lift:return turn redial frame acquire";
    assert!(arrived(&format!("{failed} press:letter lift:letter")).is_empty());
    assert_eq!(
        arrived(&format!("{failed} tap-terminal press:letter")),
        ["A:1"]
    );
}

/// shell/key_band/mod.rs:43-98: the latch belongs to its destination, which a
/// tap only leaves for a moment.
#[test]
fn a_latch_outlives_a_tap_on_the_terminal() {
    let glass = App {
        hardware: false,
        ..App::default()
    };
    let mut sim = Sim::<Legacy>::new(glass, Timing::AtOnce);
    for word in ["band-control", "tap-terminal"] {
        let Some(step) = step(word) else {
            panic!("no step {word}");
        };
        sim.apply(step);
    }
    assert!(sim.input.band.control);
}

/// terminal_input_tests.rs:262: keys typed before the frame of a new size
/// wait in order.
#[test]
fn a_resize_queues() {
    assert_eq!(
        arrived("resize press:letter lift:letter press:return lift:return frame"),
        ["A:1", "A:<enter>"]
    );
}

/// docs/uikit-facts.md F1: the text of a key comes after its press. The app
/// sends Return in its KeyDown, and Command-F moves the focus in its own.
#[test]
fn on_an_ipad_a_key_overtakes_the_letter_before_it() {
    let arrived = |steps| run_at(Timing::Pad, steps).0;
    assert_eq!(
        arrived("press:letter turn press:return"),
        ["A:1", "A:<enter>"]
    );
    assert_eq!(
        arrived("press:letter press:return turn"),
        ["A:<enter>", "A:1"]
    );
    let (_, sim) = run_at(Timing::Pad, "press:letter press:open:find turn");
    assert_eq!(
        crate::machine::Machine::field(&sim.input, crate::app::Surface::Find, 0),
        "1"
    );
}

/// action_view.rs:55-63: the host is not asked for a second tab while the
/// first is on its way.
#[test]
fn a_second_switch_is_refused_while_one_waits() {
    let (_, sim) = run("switch-tab:B switch-tab:A");
    assert_eq!(sim.app.asked, Some(crate::app::Name::B));
    assert_eq!(sim.app.older, None);
}

/// palette/field.rs:117-121 and forward_sheet/field.rs:82-85: after a dead
/// key UIKit inserts the accent and the line break of Return as one text.
#[test]
fn a_line_break_in_text_is_refused_by_the_palette() {
    let (_, sim) = run_at(Timing::Pad, "open:palette press:accent press:return");
    let text = crate::machine::Machine::field(&sim.input, crate::app::Surface::Palette, 0);
    assert_eq!(text, "^");
}

/// shell/key_band/sync.rs:45: a hardware keyboard takes the key band away, so
/// nobody can tap its Control.
#[test]
fn a_hardware_keyboard_hides_the_key_band() {
    let offered = |hardware| {
        let app = App {
            hardware,
            ..App::default()
        };
        let steps = Sim::<Legacy>::new(app, Timing::Pad).steps();
        steps.contains(&crate::step::Step::BandControl)
    };
    assert!(offered(false));
    assert!(!offered(true));
}

/// live.rs:254-277: a snapshot that names another pane drops the surface of
/// the old one, and what is typed until the new one comes is refused.
#[test]
fn keys_between_an_answer_and_its_frame_are_lost() {
    let steps = "switch-tab:B answer-early acquire press:letter lift:letter frame";
    assert!(arrived(steps).is_empty());
    assert_eq!(arrived(&format!("{steps} press:letter")).len(), 1);
}
