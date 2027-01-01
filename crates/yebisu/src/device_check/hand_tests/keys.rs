//! The stage `keys` of the catalog.
use super::session::Hand;

/// The prompt of pane `p1` of the practice host.
const PROMPT: &str = "h1/p1 $";

pub(super) fn printf(hand: &mut Hand<'_>) {
    hand.ipad.tap_terminal();
    hand.ipad.wait(200);
    hand.ipad.type_text("printf 'M1-once\\n'z");
    hand.ipad.tap_key("backspace");
    hand.ipad.tap_key("enter");
    hand.ipad.until(|ipad| ipad.last_row() == PROMPT);
    let commands = hand.ipad.rows();
    let commands: Vec<&String> = commands.iter().filter(|r| r.contains("printf")).collect();
    let extra = commands.iter().any(|row| row.ends_with('z'));
    let commands = commands.len();
    let outputs = hand.ipad.count_rows(|row| row == "M1-once");
    hand.answer(
        "lines",
        match (commands, outputs) {
            _ if extra => "z_left",
            (_, 0) => "no_output",
            (2.., _) => "command_twice",
            (_, 2..) => "output_twice",
            _ => "one_each",
        },
    );
}

pub(super) fn text(hand: &mut Hand<'_>) {
    const TEXT: &str = "fresh-156; Kilo (maru), ok?";
    hand.ipad.type_text(TEXT);
    let whole = format!("{PROMPT} {TEXT}");
    hand.ipad.until(|ipad| ipad.last_row() == whole);
    let shown = hand.ipad.last_row();
    let count = |text: &str, letter: char| text.chars().filter(|other| *other == letter).count();
    let missing = whole
        .chars()
        .any(|letter| count(&shown, letter) < count(&whole, letter));
    let doubled = shown
        .chars()
        .any(|letter| count(&shown, letter) > count(&whole, letter));
    hand.answer(
        "typed",
        match (missing, doubled) {
            (false, false) => "each_once",
            (true, false) => "missing",
            (false, true) => "doubled",
            (true, true) => "both",
        },
    );
}

/// The picker of iPadOS brings the emoji as text, without a key.
pub(super) fn emoji(hand: &mut Hand<'_>) {
    hand.ipad.insert_text("🌙");
}

pub(super) fn arrow_held(hand: &mut Hand<'_>) {
    hand.ipad.press("up");
    hand.ipad.wait(2000);
    hand.ipad.lift("up");
}

pub(super) fn ctrl_held(hand: &mut Hand<'_>) {
    hand.ipad.press("ctrl");
    hand.ipad.wait(60);
    hand.ipad.press("g");
    hand.ipad.wait(1000);
    hand.ipad.lift("ctrl");
    hand.ipad.wait(60);
    hand.ipad.lift("g");
    hand.ipad.wait(300);
    hand.ipad.tap_key("j");
}

pub(super) fn cat(hand: &mut Hand<'_>) {
    hand.ipad.type_text("nekox");
    hand.ipad.tap_key("backspace");
    hand.ipad.tap_key("enter");
    for key in ["left", "right", "up", "down"] {
        hand.ipad.tap_key(key);
    }
    hand.ipad.press("ctrl");
    hand.ipad.tap_key("c");
    hand.ipad.lift("ctrl");
    hand.ipad.until(|ipad| ipad.last_row() == PROMPT);
    let rows = hand.ipad.count_rows(|row| row == "neko");
    hand.answer(
        "neko",
        match rows {
            0 => "none",
            1 => "one",
            2 => "two",
            _ => "more",
        },
    );
    // `cat` itself stands behind the first prompt.
    let prompts = hand.ipad.count_rows(|row| row == PROMPT);
    hand.answer(
        "after",
        match prompts {
            0 => "cat",
            1 => "prompt",
            _ => "prompts",
        },
    );
}

pub(super) fn escape(hand: &mut Hand<'_>) {
    hand.ipad.tap_key("i");
    hand.ipad.tap_key("k");
    hand.ipad.tap_key("escape");
    let shows = |mode: &'static str| move |row: &str| row.contains(mode);
    hand.ipad.until(|ipad| ipad.count_rows(shows("NORMAL")) > 0);
    let mode = if hand.ipad.count_rows(shows("INSERT")) > 0 {
        "insert"
    } else if hand.ipad.count_rows(shows("NORMAL")) > 0 {
        "normal"
    } else {
        "neither"
    };
    hand.answer("mode", mode);
}
