//! What goes wrong on purpose, and which claims must notice. A [`Bend`] changes
//! the app's state or what UIKit does at one moment of an otherwise faultless
//! play; the hand goes on and answers what it then sees.
//!
//! Each row names one item of every claim that fails; the others pass. `open`
//! are claims that can only stay unproven: what they wait for never came.
use super::ipad::{Bends, Ipad, Moment};
use crate::terminal_input::GeneratedInput;
use gpui::{Keystroke, px};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};

pub(super) struct Fault {
    pub(super) gesture: &'static str,
    pub(super) bends: Bends,
    pub(super) fails: &'static [&'static str],
    pub(super) open: &'static [&'static str],
}

// ---- what yebisu could do wrong

/// yebisu sends `event` to the pane that has the focus, asked by nobody.
pub(super) fn slip(ipad: &mut Ipad<'_>, event: ClientPaneInputEvent) {
    ipad.app(|this, _, _| {
        this.refresh_terminal_input();
        if let Some(destination) = this.terminal.input.destination.clone() {
            this.send_terminal(GeneratedInput { destination, event });
        }
    });
}

/// [`slip`] within a gesture. The record does not know of it, so this waits
/// until the host has it.
pub(super) fn send(ipad: &mut Ipad<'_>, event: ClientPaneInputEvent) {
    ipad.arrive();
    let before = ipad.arrived();
    slip(ipad, event);
    ipad.until(|ipad| ipad.arrived() > before);
}

/// A text of the gesture before, which the running one does not get to see.
pub(super) fn send_late(ipad: &mut Ipad<'_>, text: &str) {
    slip(ipad, ClientPaneInputEvent::TextCommit(text.into()));
}

pub(super) fn send_text(ipad: &mut Ipad<'_>, text: &str) {
    send(ipad, ClientPaneInputEvent::TextCommit(text.into()));
}

pub(super) fn send_key(ipad: &mut Ipad<'_>, code: ClientKeyCode, kind: ClientKeyKind) {
    send(
        ipad,
        ClientPaneInputEvent::Key {
            code,
            modifiers: 0,
            kind,
            repeat_count: 1,
            shifted_codepoint: None,
            generated_text: None,
            tracks_release: false,
            physical_key_id: None,
            windows_record: None,
        },
    );
}

/// yebisu refuses input until a tap on the terminal, or [`accept`]. Unlike the
/// hold of a window that is too small, the next frame does not end it.
pub(super) fn refuse(ipad: &mut Ipad<'_>) {
    ipad.app(|this, _, _| this.terminal.input.hold_until_tap("a deliberate fault"));
}

pub(super) fn accept(ipad: &mut Ipad<'_>) {
    ipad.app(|this, _, _| this.terminal.input.fresh_gesture());
}

fn drop_composition(ipad: &mut Ipad<'_>) {
    ipad.app(|this, _, cx| {
        this.terminal.input.discard();
        cx.notify();
    });
}

/// yebisu answers from a grid that is `columns` beside the one it painted.
fn answer_beside(ipad: &mut Ipad<'_>, columns: f32) {
    ipad.app(|this, _, _| {
        let geometry = &mut this.terminal.geometry;
        geometry.grid.origin.x += px(geometry.cell_width * columns);
    });
}

/// The marked text went with its old pane; waits until the new one takes input.
pub(super) fn new_pane(ipad: &mut Ipad<'_>) {
    ipad.must("the new pane", |ipad| {
        ipad.app(|this, _, _| {
            this.refresh_terminal_input();
            this.terminal.input.destination.is_some()
        })
    });
}

fn is_landscape(ipad: &mut Ipad<'_>) -> bool {
    let size = ipad.cx.update(|window, _| window.viewport_size());
    size.width > size.height
}

// ---- what UIKit could do wrong

/// The SDK's timer misses the release and goes on.
fn repeat_on(ipad: &mut Ipad<'_>, key: &'static str) {
    let key = Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}"));
    for _ in 0..3 {
        ipad.key_down(&key, true);
        ipad.wait(33);
    }
}

/// A test for each row, and the list of all rows of a stage.
macro_rules! faults {
    ($($test:ident: $gesture:literal, [$($at:expr => $bend:expr,)*],
        fails $fails:expr, open $open:expr;)*) => {
        pub(super) const FAULTS: &[(&str, $crate::device_check::hand_tests::faults::Fault)] = &[$((
            stringify!($test),
            $crate::device_check::hand_tests::faults::Fault {
                gesture: $gesture,
                bends: &[$(($at, $bend),)*],
                fails: &$fails,
                open: &$open,
            },
        ),)*];
        $(
            #[gpui::test]
            fn $test(cx: &mut gpui::TestAppContext) {
                if super::alone(concat!(module_path!(), "::", stringify!($test))) {
                    super::fails(stringify!($test), cx);
                }
            }
        )*
    };
}
pub(super) use faults;

faults! {
    a_letter_of_a_command_is_doubled: "keys.printf",
        [Moment::AfterText(3) => |ipad| send_text(ipad, "i"),],
        fails ["dc-p4/2.3", "dc-p4/2.4", "dc-p4/3.4"], open [];
    a_command_runs_twice: "keys.printf",
        [Moment::Released("enter") => |ipad| send_text(ipad, "printf 'M1-once\\n'\n"),],
        fails ["dc-p4/2.3", "dc-p4/2.4", "dc-p4/3.4"], open [];
    a_letter_is_doubled: "keys.text",
        [Moment::AfterText(4) => |ipad| send_text(ipad, "s"),],
        fails ["dc-p4/2.5", "dc-p4/2.6", "s156/mx-1.1"], open [];
    a_letter_is_refused: "keys.text",
        [Moment::BeforeText(4) => refuse, Moment::AfterText(4) => accept,],
        fails ["dc-p4/2.5", "dc-p4/2.6", "s156/mx-1.1"], open [];
    a_letter_is_never_typed: "keys.text",
        [Moment::BeforeText(4) => |ipad| ipad.mute = true,
         Moment::AfterText(4) => |ipad| ipad.mute = false,],
        fails ["dc-p4/2.5", "dc-p4/2.6", "s156/mx-1.1"], open [];
    a_paste_comes_with_a_letter: "keys.text",
        [Moment::AfterText(4) => |ipad| send(ipad, ClientPaneInputEvent::Paste("x".into())),],
        fails ["dc-p4/2.5", "dc-p4/2.6", "s156/mx-1.1", "dc-log-p8/p8mod.33"], open [];
    an_emoji_comes_twice: "keys.emoji",
        [Moment::AfterText(1) => |ipad| ipad.insert_text("🌙"),],
        fails ["dc-p4/2.7"], open [];
    a_held_arrow_repeats_after_its_release: "keys.arrow_held",
        [Moment::Released("up") => |ipad| repeat_on(ipad, "up"),],
        fails ["dc-p4/3.8", "dc-p4/3.9", "dc-p4/4.3"], open [];
    a_held_arrow_stops_repeating: "keys.arrow_held",
        [Moment::Repeated(5) => |ipad| ipad.keyboard.repeat = None,],
        fails ["dc-p4/3.8", "dc-p4/3.9", "dc-p4/4.3"], open [];
    a_release_is_not_sent: "keys.arrow_held",
        [Moment::Releasing("up") => |ipad| {
            ipad.app(|this, _, _| this.terminal.input.held = Default::default());
        },],
        fails ["dc-p4/4.3"], open [];
    a_held_chord_repeats_after_its_release: "keys.ctrl_held",
        [Moment::Released("g") => |ipad| repeat_on(ipad, "ctrl-g"),],
        fails ["dc-p4/4.7", "dc-p4/4.6", "dc-p4/3.10"], open [];
    control_stays_down: "keys.ctrl_held",
        [Moment::Released("g") => |ipad| ipad.keyboard.modifiers.control = true,],
        fails ["dc-p4/4.6", "dc-p4/3.10"], open [];
    backspace_deletes_two: "keys.cat",
        [Moment::Released("backspace") => |ipad| {
            send_key(ipad, ClientKeyCode::Backspace, ClientKeyKind::Press);
        },],
        fails ["dc-p4/3.1", "dc-p4/3.2", "dc-p4/3.3", "s156/hw-7.29"], open [];
    an_arrow_is_refused: "keys.cat",
        [Moment::Pressing("left") => refuse, Moment::Released("left") => accept,],
        fails ["dc-p4/3.1", "dc-p4/3.2", "dc-p4/3.3", "s156/hw-7.29"], open [];
    control_c_comes_twice: "keys.cat",
        [Moment::Released("c") => |ipad| {
            let key = Keystroke::parse("ctrl-c").unwrap_or_default();
            ipad.key_down(&key, false);
        },],
        fails ["dc-p4/3.1", "dc-p4/3.2", "dc-p4/3.3", "dc-p4/3.6", "s156/hw-7.29"], open [];
    a_release_is_sent_to_a_host_that_wants_none: "keys.cat",
        [Moment::Released("left") => |ipad| {
            send_key(ipad, ClientKeyCode::Left, ClientKeyKind::Release);
        },],
        fails ["dc-p4/3.1", "dc-p4/3.2", "dc-p4/3.3", "dc-p4/3.6", "s156/hw-7.29", "s156/hw-7.30"],
        open [];
    escape_is_refused: "keys.escape",
        [Moment::Pressing("escape") => refuse, Moment::Released("escape") => accept,],
        fails ["dc-p4/3.7"], open [];
    a_confirmed_sentence_comes_twice: "ime.sentence",
        [Moment::AfterText(1) => |ipad| send_text(ipad, "今日は日本語を入力する"),],
        fails ["dc-p4/5.3", "dc-p4/5.4"], open [];
    a_letter_of_the_reading_is_sent: "ime.sentence",
        [Moment::Released("k") => |ipad| send_text(ipad, "k"),],
        fails ["dc-p4/5.3", "dc-p4/5.4"], open [];
    a_sentence_is_dropped_while_it_is_converted: "ime.sentence",
        [Moment::Pressing("right") => drop_composition,],
        fails ["dc-p4/5.1", "dc-p4/5.2", "dc-p4/5.3", "dc-p4/5.4"], open [];
    the_candidates_are_at_the_first_clause: "ime.sentence",
        [Moment::BeforeAsk => |ipad| answer_beside(ipad, -3.),],
        fails ["dc-p4/5.2"], open [];
    ipados_puts_the_candidates_elsewhere: "ime.sentence",
        [Moment::Asked => |ipad| {
            // yebisu said the right place, so only the eye can tell.
            if let Some(window) = &mut ipad.candidates {
                window.origin.y += px(200.);
            }
        },],
        fails ["dc-p4/5.2"], open [];
    a_sentence_is_lost_at_the_rotation: "ime.rotate",
        [Moment::Turned => drop_composition,],
        fails ["dc-p4/6.1", "dc-p4/6.2", "dc-p4/6.7", "dc-p4/6.8", "dc-p4/6.9", "dc-p4/6.10"],
        open [];
    the_clause_is_lost_at_the_rotation: "ime.rotate",
        [Moment::Turned => |ipad| {
            ipad.wait(1000);
            if let Some((text, _)) = ipad.composing.clone() {
                ipad.compose(&text, 0..3);
            }
        },],
        fails ["dc-p4/6.1", "dc-p4/6.2"],
        open ["dc-p4/6.7", "dc-p4/6.8", "dc-p4/6.9", "dc-p4/6.10"];
    the_candidates_are_wrong_in_landscape: "ime.rotate",
        [Moment::BeforeAsk => |ipad| {
            if is_landscape(ipad) {
                answer_beside(ipad, 12.);
            }
        },],
        fails ["dc-p4/6.2", "dc-p4/6.7", "dc-p4/6.8", "dc-p4/6.9", "dc-p4/6.10"], open [];
    ipados_does_not_ask_after_the_rotation: "ime.rotate",
        [Moment::Turned => |ipad| ipad.deaf = true,],
        fails [], open ["dc-p4/6.2", "dc-p4/6.7", "dc-p4/6.8", "dc-p4/6.9", "dc-p4/6.10"];
    backspace_ends_the_composition: "ime.emoji_clause",
        [Moment::Pressing("backspace") => drop_composition,],
        fails ["dc-r1r2/r2-2.1", "dc-r1r2/r2-2.2", "dc-r1r2/r2-2.3", "dc-r1r2/r2-2.4"], open [];
    the_escape_that_cancels_is_sent_too: "ime.escape",
        [Moment::Pressing("escape") => |ipad| {
            if ipad.composing.is_some() {
                send_key(ipad, ClientKeyCode::Esc, ClientKeyKind::Press);
            }
        },],
        fails ["dc-r1r2/r2-3.1", "dc-r1r2/r2-3.2", "dc-r1r2/r2-3.4"], open [];
    the_old_text_is_replayed_into_the_new_pane: "ime.pane_switch",
        [Moment::Dropped => |ipad| {
            new_pane(ipad);
            ipad.app(|this, _, _| this.terminal.input.fresh_gesture());
            ipad.insert_text("古い記録");
            ipad.arrive();
        },],
        fails ["dc-p4/7.1", "dc-r1r2/r2-4.1", "dc-p4/7.2", "dc-p4/7.3"], open [];
    the_candidates_are_beside_a_clause_at_the_edge: "ime.right_edge",
        [Moment::BeforeAsk => |ipad| answer_beside(ipad, 10.),],
        fails ["dc-p4/5.9", "dc-p4/5.10", "dc-p4/5.11", "dc-p4/5.12"], open [];
}
