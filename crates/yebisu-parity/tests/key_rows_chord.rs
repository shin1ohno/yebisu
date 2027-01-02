//! Chord spellings: the same ones the app's `parse_key` accepts
//! (crates/yebisu/src/actions/herdr_keys.rs), with one stored form.
use yebisu_parity::{
    Error, Result,
    key_rows::{Chord, Mods},
};

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
};
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const ALT: Mods = Mods { alt: true, ..NONE };
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const CMD: Mods = Mods { cmd: true, ..NONE };

/// A copy of `parse_key` at 2c5fd08, with its own types.
fn app_parse_key(text: &str) -> Option<(String, Mods)> {
    let text = text.trim();
    if text.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    let (modifiers, name) = if text == "+" {
        ("", "+")
    } else if let Some(modifiers) = text.strip_suffix("++") {
        (modifiers, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    let mut key = name.trim().to_ascii_lowercase();
    let mut mods = NONE;
    for modifier in modifiers.split('+').filter(|_| !modifiers.is_empty()) {
        match modifier.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "shift" => mods.shift = true,
            "alt" | "option" | "meta" => mods.alt = true,
            "cmd" | "command" | "super" => mods.cmd = true,
            _ => return None,
        }
    }
    let alias = match key.as_str() {
        "esc" => "escape",
        "return" => "enter",
        "bs" => "backspace",
        "backtab" => {
            mods.shift = true;
            "tab"
        }
        "minus" => "-",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "quote" => "'",
        "double_quote" | "double-quote" => "\"",
        "semicolon" => ";",
        "colon" => ":",
        "percent" => "%",
        "ampersand" => "&",
        "backtick" => "`",
        "plus" => "+",
        "space" | "tab" | "enter" | "escape" | "backspace" | "delete" | "insert" | "home"
        | "end" | "pageup" | "pagedown" | "left" | "right" | "up" | "down" => "",
        _ if key.chars().count() == 1 && !key.starts_with(char::is_control) => {
            mods.shift |= name.trim().starts_with(|c: char| c.is_ascii_uppercase());
            ""
        }
        _ if key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n)) =>
        {
            ""
        }
        _ => return None,
    };
    if !alias.is_empty() {
        key = alias.to_owned();
    }
    Some((key, mods))
}

/// Every modifier spelling with every key spelling, in several cases and
/// with spaces, reads as the app reads it.
#[test]
fn accepts_the_spellings_of_the_apps_parser() {
    let modifiers = [
        "",
        "ctrl+",
        "control+",
        "shift+",
        "alt+",
        "option+",
        "meta+",
        "cmd+",
        "command+",
        "super+",
        "ctrl+shift+",
        "Ctrl + ALT + ",
        "ctrl+ctrl+",
        "ctrl+alt+shift+cmd+",
        "hyper+",
        "prefix+",
        "+",
        "ctrl++",
        "ctrl+\u{202e}+",
    ];
    let names = [
        "",
        " ",
        "+",
        "++",
        "a",
        "A",
        "z",
        "0",
        "9",
        "?",
        "あ",
        "É",
        "é",
        "ß",
        "🐑",
        "👨‍👩‍👧",
        "\u{5d0}",
        "\u{200b}",
        "\u{3000}",
        "\u{202e}",
        "\u{7f}",
        "\n",
        "\u{85}",
        "esc",
        "ESC",
        "escape",
        "return",
        "Enter",
        "bs",
        "backspace",
        "back",
        "backtab",
        "minus",
        "comma",
        "period",
        "slash",
        "backslash",
        "quote",
        "double_quote",
        "double-quote",
        "semicolon",
        "colon",
        "percent",
        "ampersand",
        "backtick",
        "plus",
        "space",
        "tab",
        "delete",
        "del",
        "insert",
        "home",
        "end",
        "pageup",
        "PageDown",
        "page-up",
        "left",
        "right",
        "up",
        "down",
        "f",
        "f0",
        "f1",
        "F12",
        "f24",
        "f25",
        "f255",
        "f256",
        "f1x",
        "ab",
        "1..9",
    ];
    let mut accepted = 0;
    for modifier in modifiers {
        for name in names {
            for text in [format!("{modifier}{name}"), format!("  {modifier} {name} ")] {
                let ours = Chord::parse(&text)
                    .ok()
                    .map(|chord| (chord.key().to_owned(), chord.mods()));
                let theirs = app_parse_key(&text);
                accepted += usize::from(theirs.is_some());
                assert_eq!(ours, theirs, "{text:?}");
            }
        }
    }
    assert!(accepted > 1000, "{accepted}");
}

/// `parse_key` keeps `f01` as it is written; both send F1.
#[test]
fn a_function_key_with_a_leading_zero_is_that_function_key() -> Result<()> {
    assert_eq!(Chord::parse("ctrl+f01")?, Chord::parse("ctrl+f1")?);
    assert_eq!(Chord::parse("F012")?.key(), "f12");
    Ok(())
}

#[test]
fn the_stored_form_is_one_and_reads_back_as_the_same_chord() -> Result<()> {
    for (text, stored) in [
        ("ctrl+shift+p", "ctrl+shift+p"),
        ("Shift + Control + P", "ctrl+shift+p"),
        ("ctrl+P", "ctrl+shift+p"),
        ("super+meta+shift+control+k", "ctrl+alt+shift+cmd+k"),
        ("backtab", "shift+tab"),
        ("ctrl++", "ctrl++"),
        ("ctrl+plus", "ctrl++"),
        ("+", "+"),
        ("alt+minus", "alt+-"),
        ("option+あ", "alt+あ"),
        ("esc", "escape"),
        ("cmd+Return", "cmd+enter"),
        ("alt+F05", "alt+f5"),
    ] {
        let chord = Chord::parse(text)?;
        assert_eq!(chord.canonical(), stored, "{text}");
        assert_eq!(Chord::parse(stored)?, chord, "{stored}");
    }
    Ok(())
}

#[test]
fn labels_and_spoken_names_follow_the_ipad() -> Result<()> {
    for (text, label, spoken) in [
        ("ctrl+r", "⌃R", "Control R"),
        (
            "ctrl+alt+shift+cmd+p",
            "⌃⌥⇧⌘P",
            "Control Option Shift Command P",
        ),
        ("esc", "⎋", "Escape"),
        ("backtab", "⇧⇥", "Shift Tab"),
        ("alt+enter", "⌥↩", "Option Return"),
        ("ctrl+space", "⌃␣", "Control Space"),
        ("alt+bs", "⌥⌫", "Option Delete"),
        ("delete", "⌦", "Forward Delete"),
        ("shift+pageup", "⇧PgUp", "Shift Page Up"),
        ("cmd+left", "⌘←", "Command Left arrow"),
        ("f12", "F12", "F12"),
        ("ctrl+é", "⌃É", "Control É"),
        ("ctrl+ß", "⌃ß", "Control ß"),
        ("ctrl+/", "⌃/", "Control /"),
    ] {
        let chord = Chord::parse(text)?;
        assert_eq!(chord.label(), label, "{text}");
        assert_eq!(chord.spoken(), spoken, "{text}");
    }
    Ok(())
}

/// A letter with Shift alone is typing: the terminal has no key for it.
#[test]
fn a_chord_that_only_types_gives_its_text() -> Result<()> {
    for (text, typed) in [
        ("a", Some("a")),
        ("shift+a", Some("A")),
        ("A", Some("A")),
        ("shift+1", Some("!")),
        ("shift+/", Some("?")),
        ("shift+é", Some("É")),
        ("shift+ß", Some("ß")),
        ("shift+あ", Some("あ")),
        ("space", Some(" ")),
        ("shift+space", Some(" ")),
        ("ctrl+a", None),
        ("alt+shift+a", None),
        ("cmd+a", None),
        ("shift+tab", None),
        ("enter", None),
        ("f1", None),
        ("home", None),
    ] {
        assert_eq!(Chord::parse(text)?.typed().as_deref(), typed, "{text}");
    }
    Ok(())
}

#[test]
fn a_latch_adds_its_modifiers() -> Result<()> {
    let chord = Chord::parse("alt+b")?;
    assert_eq!(chord.with_latch(CTRL).canonical(), "ctrl+alt+b");
    assert_eq!(chord.with_latch(ALT), chord);
    assert_eq!(chord.with_latch(NONE), chord);
    assert_eq!(chord.with_latch(CMD).mods(), Mods { cmd: true, ..ALT });
    Ok(())
}

#[test]
fn a_picker_builds_a_chord_from_a_key_and_modifiers() -> Result<()> {
    assert_eq!(Chord::new("PageUp", CTRL)?.canonical(), "ctrl+pageup");
    assert_eq!(Chord::new("+", SHIFT)?.canonical(), "shift++");
    assert_eq!(Chord::new("backtab", NONE)?.canonical(), "shift+tab");
    // A key is one key, never a chord of its own.
    for key in ["ctrl+a", "", "++", "ab", "\u{202e}"] {
        assert_eq!(
            Chord::new(key, CTRL),
            Err(Error::Invalid("the key chord")),
            "{key:?}"
        );
    }
    Ok(())
}

#[test]
fn a_huge_spelling_is_refused() -> Result<()> {
    let limit = Error::TooLarge {
        what: "the key chord",
        limit: 256,
    };
    assert_eq!(
        Chord::parse(&"shift+".repeat(1_000_000)),
        Err(limit.clone())
    );
    assert_eq!(Chord::parse(&"あ".repeat(100)), Err(limit));
    // 256 bytes, the most that is read.
    let longest = format!("{}home", "shift+".repeat(42));
    assert_eq!(longest.len(), 256);
    assert_eq!(Chord::parse(&longest)?.canonical(), "shift+home");
    Ok(())
}
