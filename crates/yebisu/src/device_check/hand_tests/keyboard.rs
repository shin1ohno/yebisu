//! The hardware keyboard and the Japanese input method, as herdr-uikit brings
//! them to yebisu (read in 70a6c3a: `window/text_input/{keys,editing}.rs`,
//! `key_routing.rs`). Nothing here shows what UIKit itself does.
//!
//! A press goes to GPUI first, and UIKit types what GPUI leaves. While marked
//! text is open, or for a letter under a Japanese input source, UIKit gets the
//! press first and yebisu hears only the release. What yebisu kept repeats from
//! the SDK's timer until the key goes up.
use super::{
    eyes::Sight,
    ipad::{Ipad, Moment},
};
use crate::{
    actions::herdr_keys::TerminalInputHandler,
    device_check::recorder::{pretend, says},
};
use gpui::{
    App, InputHandler, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent,
    PlatformInput, Window,
};
use std::ops::Range;

/// The SDK's `REPEAT_DELAY`, in frames.
const REPEAT_DELAY: u32 = 15;
/// Characters a US keyboard types with Shift.
const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";

/// Who got a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Yebisu,
    /// GPUI declined it, so UIKit typed it.
    Typed,
    /// UIKit had it first.
    InputMethod,
}

/// How iPadOS hands over what it composed; it does both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Confirms {
    /// `insertText:` with the whole text.
    #[default]
    ByInserting,
    /// `unmarkText`, which leaves the text to its owner.
    ByUnmarking,
}

#[derive(Default)]
pub(super) struct Keyboard {
    /// Nobody touches it: the same events come from a test and not from a hand.
    pub(super) synthetic: bool,
    /// The Japanese input source is on.
    pub(super) japanese: bool,
    /// The layout has no `\`; Option and `¥` type it.
    pub(super) yen: bool,
    pub(super) confirms: Confirms,
    /// Keys that are down, as the SDK's press ledger counts them.
    down: Vec<String>,
    pub(super) modifiers: Modifiers,
    /// What repeats, and the frames until it does.
    pub(super) repeat: Option<(Keystroke, u32)>,
    /// Repeats of the key that is held.
    repeated: usize,
    /// Texts UIKit handed over in this gesture.
    texts: usize,
}

fn modifier(name: &str) -> Option<fn(&mut Modifiers, bool)> {
    Some(match name {
        "ctrl" => |held, on| held.control = on,
        "shift" => |held, on| held.shift = on,
        "alt" => |held, on| held.alt = on,
        "cmd" => |held, on| held.platform = on,
        _ => return None,
    })
}

/// The SDK's keystroke for the key `name` under `held`: a letter keeps its
/// Shift, a shifted symbol is a key of its own.
fn keystroke(name: &str, held: Modifiers) -> Keystroke {
    let mut modifiers = held;
    let mut chars = name.chars();
    let letter = match (chars.next(), chars.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    };
    let key_char = match name {
        "space" => Some(" ".to_owned()),
        "enter" => Some("\n".to_owned()),
        "¥" if held.alt => Some("\\".to_owned()),
        _ => letter.map(String::from),
    };
    if letter.is_some_and(|one| !one.is_ascii_alphabetic()) {
        modifiers.shift = false;
    }
    Keystroke {
        modifiers,
        key: name.to_ascii_lowercase(),
        key_char: key_char.filter(|_| !held.control && !held.platform),
    }
}

fn printable(key: &Keystroke) -> Option<&str> {
    let text = key.key_char.as_deref()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

impl Ipad<'_> {
    /// Calls yebisu's text input the way the SDK does.
    pub(super) fn text_input<R>(
        &mut self,
        call: impl FnOnce(&mut TerminalInputHandler, &mut Window, &mut App) -> R,
    ) -> R {
        let view = self.view.clone();
        let done = self.cx.update(|window, cx| {
            let bounds = view.read(cx).terminal.canvas_bounds.unwrap_or_default();
            let mut handler = TerminalInputHandler::new(bounds, view);
            call(&mut handler, window, cx)
        });
        self.cx.run_until_parked();
        done
    }

    /// The SDK's ledger, which the recorder reads for the origin of a key.
    pub(super) fn ledger(&self) {
        let down = u8::try_from(self.keyboard.down.len()).unwrap_or(u8::MAX);
        pretend::ipad((!self.keyboard.synthetic).then_some(down));
    }

    /// Texts are counted anew in each gesture.
    pub(super) fn count_texts_anew(&mut self) {
        self.keyboard.texts = 0;
    }

    // ---- keys

    /// A key goes down and stays down.
    pub(super) fn press(&mut self, name: &str) -> Route {
        self.moves();
        self.bend(Moment::Pressing(name));
        self.keyboard.down.push(name.to_owned());
        self.ledger();
        self.busy = true;
        if let Some(set) = modifier(name) {
            set(&mut self.keyboard.modifiers, true);
            self.modifiers_changed();
            return Route::Yebisu;
        }
        // Command-F and the others are the iPad's, whatever system runs the test.
        self.view
            .update(self.cx, |this, _| this.terminal.ipad_keys = true);
        let key = keystroke(name, self.keyboard.modifiers);
        if let Some(digit) = ["(", ")"].iter().position(|sign| *sign == name) {
            // On a US keyboard these are 9 and 0, on a Japanese one 8 and 9.
            let digit = digit + if self.keyboard.yen { 0 } else { 1 };
            says::presses([0x25, 0x26, 0x27][digit], name, ["8", "9", "0"][digit]);
        }
        self.keyboard.repeat = None;
        if self.uikit_first(&key) {
            return Route::InputMethod;
        }
        if self.key_down(&key, false) {
            self.keyboard.repeat = Some((key, REPEAT_DELAY));
            self.keyboard.repeated = 0;
            return Route::Yebisu;
        }
        if let Some(text) = printable(&key) {
            let text = text.to_owned();
            self.insert_text(&text);
        }
        Route::Typed
    }

    /// The key goes up.
    pub(super) fn lift(&mut self, name: &str) {
        self.bend(Moment::Releasing(name));
        self.keyboard.down.retain(|down| down != name);
        self.ledger();
        self.busy = true;
        if let Some(set) = modifier(name) {
            set(&mut self.keyboard.modifiers, false);
            return self.modifiers_changed();
        }
        let keystroke = keystroke(name, self.keyboard.modifiers);
        let stops = |repeat: &(Keystroke, u32)| repeat.0.key == keystroke.key;
        if self.keyboard.repeat.as_ref().is_some_and(stops) {
            self.keyboard.repeat = None;
        }
        self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        self.bend(Moment::Released(name));
    }

    /// Down and up again, as in typing.
    pub(super) fn tap_key(&mut self, name: &str) -> Route {
        let route = self.press(name);
        self.wait(70);
        self.lift(name);
        self.wait(70);
        route
    }

    /// Types `text` letter by letter, each with its Shift.
    pub(super) fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            let shift = letter.is_ascii_uppercase() || SHIFTED.contains(letter);
            let option = letter == '\\' && self.keyboard.yen;
            let name = match letter {
                ' ' => "space".to_owned(),
                _ if option => "¥".to_owned(),
                letter => letter.to_string(),
            };
            if shift {
                self.press("shift");
            }
            if option {
                self.press("alt");
            }
            self.press(&name);
            self.wait(40);
            self.lift(&name);
            if shift {
                self.lift("shift");
            }
            if option {
                self.lift("alt");
            }
            self.wait(30);
        }
    }

    /// The hand leaves the keyboard and the glass: no key stays down, and no finger.
    pub(super) fn let_go(&mut self) {
        self.lifts_the_finger();
        for name in self.keyboard.down.clone() {
            self.lift(&name);
        }
        self.keyboard.repeat = None;
    }

    fn modifiers_changed(&mut self) {
        self.cx.simulate_event(ModifiersChangedEvent {
            modifiers: self.keyboard.modifiers,
            capslock: gpui::Capslock { on: false },
        });
    }

    pub(super) fn dispatch(&mut self, event: PlatformInput) -> bool {
        let done = self
            .cx
            .update(|window, cx| window.dispatch_event(event, cx));
        self.cx.run_until_parked();
        !done.propagate || done.default_prevented
    }

    /// One `KeyDown`; whether yebisu kept it.
    pub(super) fn key_down(&mut self, key: &Keystroke, is_held: bool) -> bool {
        self.busy = true;
        self.dispatch(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: key.clone(),
            is_held,
            prefer_character_input: false,
        }))
    }

    /// The SDK's repeat timer, once a frame.
    pub(super) fn repeat_key(&mut self) {
        let Some((key, left)) = self.keyboard.repeat.take() else {
            return;
        };
        if left == 0 {
            self.key_down(&key, true);
            self.keyboard.repeated += 1;
        }
        self.keyboard.repeat = Some((key, left.saturating_sub(1)));
        if left == 0 {
            self.bend(Moment::Repeated(self.keyboard.repeated));
        }
    }

    fn uikit_first(&mut self, key: &Keystroke) -> bool {
        if key.modifiers.platform || key.modifiers.control {
            return false;
        }
        let japanese = self.keyboard.japanese && printable(key).is_some();
        self.text_input(|input, window, cx| {
            input.marked_text_range(window, cx).is_some()
                || (japanese && input.prefers_ime_for_printable_keys(window, cx))
        })
    }

    // ---- text

    /// `insertText:`. UIKit types only into a view that takes text.
    pub(super) fn insert_text(&mut self, text: &str) {
        self.keyboard.texts += 1;
        let count = self.keyboard.texts;
        self.bend(Moment::BeforeText(count));
        self.busy = true;
        if !self.mute {
            self.text_input(|input, window, cx| {
                if input.accepts_text_input(window, cx) {
                    input.replace_text_in_range(None, text, window, cx);
                }
            });
        }
        self.bend(Moment::AfterText(count));
    }

    /// `setMarkedText:selectedRange:`. iPadOS asks for the clause's place at
    /// once and again when the text is drawn.
    pub(super) fn compose(&mut self, text: &str, clause: Range<usize>) {
        if self.composing.is_none() {
            self.marked_text = Sight::Whole;
        }
        self.composing = (!text.is_empty()).then(|| (text.to_owned(), clause.clone()));
        let text = text.to_owned();
        self.candidates = self.text_input(move |input, window, cx| {
            if !text.is_empty() {
                input.replace_and_mark_text_in_range(None, &text, Some(clause.clone()), window, cx);
                let marked = input.marked_text_range(window, cx)?;
                let clause = marked.start + clause.start..marked.start + clause.end;
                return input.bounds_for_range(clause, window, cx);
            }
            if let Some(marked) = input.marked_text_range(window, cx) {
                input.replace_text_in_range(Some(marked), "", window, cx);
            }
            None
        });
        self.ask();
        self.look();
    }

    /// `firstRectForRange:` for the clause; the candidate window goes there.
    pub(super) fn ask(&mut self) {
        let Some((_, clause)) = self.composing.clone().filter(|_| !self.deaf) else {
            return;
        };
        self.bend(Moment::BeforeAsk);
        self.candidates = self.text_input(|input, window, cx| {
            let marked = input.marked_text_range(window, cx)?;
            let clause = marked.start + clause.start..marked.start + clause.end;
            input.bounds_for_range(clause, window, cx)
        });
        self.bend(Moment::Asked);
    }

    /// A key the input method answers with new marked text.
    fn composing_key(&mut self, name: &str, text: &str, clause: Range<usize>) {
        if self.press(name) == Route::InputMethod {
            self.compose(text, clause);
        }
        self.wait(50);
        self.lift(name);
        self.wait(20);
    }

    /// Types `kana` in Romaji behind `before`, where the marked text goes on
    /// with `after`.
    pub(super) fn type_kana_between(&mut self, before: &str, kana: &str, after: &str) {
        for (key, shown) in romaji(kana) {
            let head = format!("{before}{shown}");
            let caret = utf16(&head);
            self.composing_key(&key, &format!("{head}{after}"), caret..caret);
        }
    }

    pub(super) fn type_kana(&mut self, kana: &str) {
        self.type_kana_between("", kana, "");
    }

    /// Space converts the reading to `clauses`, the right arrow goes on to the
    /// clause at `chosen`, and Space once more opens its candidates.
    pub(super) fn convert(&mut self, clauses: &[&str], chosen: usize) {
        let text = clauses.concat();
        let clause = |index: usize| {
            let from = utf16(&clauses[..index].concat());
            from..from + utf16(clauses[index])
        };
        self.composing_key("space", &text, clause(0));
        self.wait(300);
        for index in 1..=chosen {
            self.composing_key("right", &text, clause(index));
            self.wait(300);
        }
        self.composing_key("space", &text, clause(chosen));
        // The hand looks where the candidates are.
        self.wait(900);
    }

    /// Return confirms what is composed.
    pub(super) fn confirm(&mut self) {
        if self.press("enter") == Route::InputMethod
            && let Some((text, _)) = self.composing.take()
        {
            self.candidates = None;
            match self.keyboard.confirms {
                Confirms::ByInserting => self.insert_text(&text),
                Confirms::ByUnmarking => self.unmark_text(),
            }
        }
        self.wait(70);
        self.lift("enter");
        self.wait(70);
    }

    /// The SDK's `unmark_text`.
    fn unmark_text(&mut self) {
        self.busy = true;
        self.text_input(|input, window, cx| {
            let Some(marked) = input.marked_text_range(window, cx) else {
                return;
            };
            let mut found = None;
            if let Some(text) = input.text_for_range(marked.clone(), &mut found, window, cx) {
                let selection = input.selected_text_range(false, window, cx);
                input.replace_text_in_range(Some(found.unwrap_or(marked)), &text, window, cx);
                if let Some(selection) = selection {
                    input.set_selected_text_range(selection.range, window, cx);
                }
            }
        });
    }

    /// Escape takes the composition back.
    pub(super) fn cancel(&mut self) {
        self.composing_key("escape", "", 0..0);
    }

    /// Backspace on the selected clause: the SDK's `delete_backward`.
    pub(super) fn delete_clause(&mut self) {
        if self.press("backspace") == Route::InputMethod
            && let Some((text, clause)) = self.composing.take()
        {
            self.text_input(|input, window, cx| {
                if let Some(selection) = input.selected_text_range(false, window, cx) {
                    input.replace_text_in_range(Some(selection.range), "", window, cx);
                }
            });
            let units: Vec<u16> = text.encode_utf16().collect();
            let rest = [&units[..clause.start], &units[clause.end..]].concat();
            let rest = String::from_utf16_lossy(&rest);
            self.composing = Some((rest, clause.start..clause.start));
            self.ask();
        }
        self.wait(70);
        self.lift("backspace");
        self.wait(400);
    }

    /// iPadOS forgets a composition yebisu dropped, and its candidates go.
    pub(super) fn notice_drop(&mut self) {
        if self.composing.is_some()
            && self
                .text_input(|input, window, cx| input.marked_text_range(window, cx))
                .is_none()
        {
            self.composing = None;
            self.candidates = None;
            self.bend(Moment::Dropped);
        }
    }
}

pub(super) fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Two characters before one, as an input method reads them.
const ROMAJI: &[(&str, &str)] = &[
    // keep-sorted start
    ("あ", "a"),
    ("い", "i"),
    ("う", "u"),
    ("え", "e"),
    ("お", "o"),
    ("か", "ka"),
    ("が", "ga"),
    ("き", "ki"),
    ("きゅ", "kyu"),
    ("きょ", "kyo"),
    ("ぎ", "gi"),
    ("く", "ku"),
    ("ぐ", "gu"),
    ("け", "ke"),
    ("げ", "ge"),
    ("こ", "ko"),
    ("ご", "go"),
    ("さ", "sa"),
    ("ざ", "za"),
    ("し", "si"),
    ("しゅ", "syu"),
    ("しょ", "syo"),
    ("じ", "zi"),
    ("じょ", "zyo"),
    ("す", "su"),
    ("ず", "zu"),
    ("せ", "se"),
    ("ぜ", "ze"),
    ("そ", "so"),
    ("ぞ", "zo"),
    ("た", "ta"),
    ("だ", "da"),
    ("ち", "ti"),
    ("ちゅ", "tyu"),
    ("ちょ", "tyo"),
    ("つ", "tu"),
    ("て", "te"),
    ("で", "de"),
    ("と", "to"),
    ("ど", "do"),
    ("な", "na"),
    ("に", "ni"),
    ("にゅ", "nyu"),
    ("ぬ", "nu"),
    ("ね", "ne"),
    ("の", "no"),
    ("は", "ha"),
    ("ば", "ba"),
    ("ひ", "hi"),
    ("び", "bi"),
    ("ふ", "hu"),
    ("ぶ", "bu"),
    ("へ", "he"),
    ("べ", "be"),
    ("ほ", "ho"),
    ("ぼ", "bo"),
    ("ま", "ma"),
    ("み", "mi"),
    ("む", "mu"),
    ("め", "me"),
    ("も", "mo"),
    ("や", "ya"),
    ("ゆ", "yu"),
    ("よ", "yo"),
    ("ら", "ra"),
    ("り", "ri"),
    ("りょ", "ryo"),
    ("る", "ru"),
    ("れ", "re"),
    ("ろ", "ro"),
    ("わ", "wa"),
    ("を", "wo"),
    ("ん", "nn"),
    ("ー", "-"),
    // keep-sorted end
];

/// Each key for `kana`, with what stands there after it.
fn romaji(kana: &str) -> Vec<(String, String)> {
    let mut keys = Vec::new();
    let mut done = String::new();
    let mut rest = kana;
    while !rest.is_empty() {
        // A small tsu doubles the consonant behind it.
        let after = rest.strip_prefix('っ');
        let from = after.unwrap_or(rest);
        let (sound, typed) = ROMAJI
            .iter()
            .filter(|(sound, _)| from.starts_with(sound))
            .max_by_key(|(sound, _)| sound.len())
            .unwrap_or_else(|| panic!("no Romaji for {from}"));
        if after.is_some() {
            let first = &typed[..1];
            keys.push((first.to_owned(), format!("{done}{first}")));
            done.push('っ');
        }
        for (index, key) in typed.char_indices() {
            let last = index + 1 == typed.len();
            let shown = if last { sound } else { &typed[..=index] };
            keys.push((key.to_string(), format!("{done}{shown}")));
        }
        done.push_str(sound);
        rest = &from[sound.len()..];
    }
    keys
}
