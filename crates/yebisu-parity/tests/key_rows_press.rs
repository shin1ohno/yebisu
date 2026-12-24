//! What a press does, for every kind of key, with and without a latch and
//! a composition.
use yebisu_parity::{
    Result,
    key_rows::{
        Chord, Draft, EDIT_ID, Edit, Effect, KeyRows, MORE_ID, Mods, Press, Sends, Snippet, press,
    },
};

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
};
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const ALT: Mods = Mods { alt: true, ..NONE };
const CMD: Mods = Mods { cmd: true, ..NONE };

fn key(text: &str) -> Result<Effect> {
    Ok(Effect::Key(Chord::parse(text)?))
}

fn command(text: &str) -> Result<Effect> {
    Ok(Effect::CommandChord(Chord::parse(text)?))
}

fn commit(text: &str) -> Result<Effect> {
    Ok(Effect::Commit(Snippet::new(text)?))
}

/// The press did `effects` and spent the latch.
fn did(effects: impl IntoIterator<Item = Effect>) -> Press {
    Press {
        latch: NONE,
        effects: effects.into_iter().collect(),
    }
}

/// The press did nothing and left `latch` alone.
fn nothing(latch: Mods) -> Press {
    Press {
        latch,
        effects: Vec::new(),
    }
}

/// The defaults with one custom key, id 1000.
fn with(sends: Sends) -> Result<KeyRows> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::AddCustom(Draft {
        label: "x".into(),
        name: String::new(),
        sends,
    }))?;
    Ok(rows)
}

fn snippet(text: &str, enter: bool) -> Sends {
    Sends::Text {
        text: text.into(),
        enter,
    }
}

#[test]
fn ctrl_alt_and_command_latch_and_unlatch() {
    let rows = KeyRows::default();
    let mut latch = NONE;
    for (id, expected) in [
        (0, CTRL),
        (1, Mods { alt: true, ..CTRL }),
        (0, ALT),
        (15, Mods { cmd: true, ..ALT }),
        (1, CMD),
        (15, NONE),
    ] {
        let press = press(&rows, id, latch, false);
        assert_eq!(press, nothing(expected), "{id}");
        latch = press.latch;
    }
}

#[test]
fn a_key_takes_the_latch_and_spends_it() -> Result<()> {
    let rows = KeyRows::default();
    for (id, latch, effect) in [
        (3, NONE, key("tab")?),
        (2, ALT, key("alt+escape")?),
        (11, CTRL, key("ctrl+left")?),
        (3, CMD, command("cmd+tab")?),
        (100, NONE, key("pageup")?),
        (102, CTRL, key("ctrl+home")?),
        (104, NONE, key("enter")?),
        (105, NONE, key("delete")?),
        (117, NONE, key("f12")?),
        (118, NONE, key("shift+tab")?),
        (118, CTRL, key("ctrl+shift+tab")?),
    ] {
        assert_eq!(press(&rows, id, latch, false), did([effect]), "{id}");
    }
    Ok(())
}

#[test]
fn a_symbol_types_or_becomes_a_chord_with_the_latch() -> Result<()> {
    let rows = KeyRows::default();
    for (id, latch, effect) in [
        (18, NONE, commit("|")?),
        (7, CTRL, key("ctrl+[")?),
        (20, ALT, key("alt+/")?),
        (21, CMD, command("cmd+-")?),
    ] {
        assert_eq!(press(&rows, id, latch, false), did([effect]), "{id}");
    }
    Ok(())
}

#[test]
fn the_other_keys_ask_the_app_and_spend_the_latch() {
    let rows = KeyRows::default();
    for (id, effect) in [
        (16, Effect::SystemPaste),
        (17, Effect::Prefix),
        (22, Effect::Hide),
        (119, Effect::Compose),
        (EDIT_ID, Effect::EditKeys),
    ] {
        assert_eq!(press(&rows, id, CTRL, false), did([effect]), "{id}");
    }
}

/// The first failing case of the study: Alt+B with Option key set to Native.
/// The effect is a chord, so the app encodes it as one whatever that is.
#[test]
fn a_custom_chord_adds_the_latch() -> Result<()> {
    let rows = with(Sends::Chord("alt+b".into()))?;
    assert_eq!(press(&rows, 1000, NONE, false), did([key("alt+b")?]));
    assert_eq!(press(&rows, 1000, CTRL, false), did([key("ctrl+alt+b")?]));
    assert_eq!(press(&rows, 1000, CMD, false), did([command("alt+cmd+b")?]));
    let rows = with(Sends::Chord("cmd+t".into()))?;
    assert_eq!(press(&rows, 1000, NONE, false), did([command("cmd+t")?]));
    Ok(())
}

/// UIKit names Shift with a symbol key by the symbol and clears Shift
/// (herdr-uikit keymap.rs), and the bindings and the encoder expect that:
/// `alt+shift+.` sent as it is would reach the shell as Alt with a period.
#[test]
fn a_shifted_symbol_is_sent_as_a_hardware_press_names_it() -> Result<()> {
    for (chord, latch, effect) in [
        ("alt+shift+.", NONE, key("alt+>")?),
        ("ctrl+shift+/", NONE, key("ctrl+?")?),
        ("shift+.", ALT, key("alt+>")?),
        ("cmd+shift+]", NONE, command("cmd+}")?),
        ("alt+shift+[", CMD, command("alt+cmd+{")?),
        // Letters and named keys keep Shift.
        ("cmd+shift+p", NONE, command("cmd+shift+p")?),
        ("ctrl+shift+tab", NONE, key("ctrl+shift+tab")?),
        ("alt+shift+é", NONE, key("alt+shift+é")?),
    ] {
        let rows = with(Sends::Chord(chord.into()))?;
        assert_eq!(press(&rows, 1000, latch, false), did([effect]), "{chord}");
    }
    Ok(())
}

/// `git status` with Return arrives as text and then a real Return key.
#[test]
fn a_snippet_is_text_and_then_return() -> Result<()> {
    let rows = with(snippet("git status", true))?;
    let expected = did([commit("git status")?, Effect::Enter]);
    assert_eq!(press(&rows, 1000, NONE, false), expected);
    // A snippet is no single key, so a latch is spent and not applied.
    assert_eq!(press(&rows, 1000, CTRL, false), expected);
    let rows = with(snippet("ls ", false))?;
    assert_eq!(press(&rows, 1000, NONE, false), did([commit("ls ")?]));
    Ok(())
}

/// A line break in a commit would run each line, so those go as one paste.
#[test]
fn a_snippet_with_lines_is_one_paste() -> Result<()> {
    let rows = with(snippet("a\r\nb\rc", true))?;
    let paste = Effect::Paste(Snippet::new("a\nb\nc")?);
    assert_eq!(press(&rows, 1000, NONE, false), did([paste, Effect::Enter]));
    Ok(())
}

#[test]
fn a_one_character_snippet_is_a_key_under_the_latch() -> Result<()> {
    let one = with(snippet("B", false))?;
    assert_eq!(press(&one, 1000, NONE, false), did([commit("B")?]));
    assert_eq!(press(&one, 1000, ALT, false), did([key("alt+shift+b")?]));
    let japanese = with(snippet("あ", false))?;
    assert_eq!(press(&japanese, 1000, CTRL, false), did([key("ctrl+あ")?]));
    let space = with(Sends::Chord("space".into()))?;
    assert_eq!(press(&space, 1000, NONE, false), did([commit(" ")?]));
    assert_eq!(press(&space, 1000, CTRL, false), did([key("ctrl+space")?]));
    // With Return it is a snippet again: `y` and Return answers a question.
    let yes = with(snippet("y", true))?;
    assert_eq!(
        press(&yes, 1000, CTRL, false),
        did([commit("y")?, Effect::Enter])
    );
    // A tab in a snippet is the character, not the key.
    let tab = with(snippet("\t", false))?;
    assert_eq!(press(&tab, 1000, CTRL, false), did([commit("\t")?]));
    Ok(())
}

/// Japanese input: a press while text is being composed changes nothing,
/// and the latch waits for the key after the commit.
#[test]
fn a_composition_is_never_disturbed() -> Result<()> {
    for sends in [
        snippet("git status", true),
        snippet("a\nb", false),
        snippet("x", false),
        Sends::Chord("alt+b".into()),
        Sends::Chord("cmd+t".into()),
        Sends::Chord("enter".into()),
        Sends::Chord("ctrl+shift+c".into()),
    ] {
        let rows = with(sends)?;
        assert_eq!(press(&rows, 1000, ALT, true), nothing(ALT));
    }
    let rows = KeyRows::default();
    for id in [2, 3, 4, 11, 18, 100, 104, 118] {
        assert_eq!(press(&rows, id, CTRL, true), nothing(CTRL), "{id}");
    }
    // Keys that send no text to the composition work as they do today.
    assert_eq!(press(&rows, 0, NONE, true), nothing(CTRL));
    assert_eq!(press(&rows, 22, NONE, true), did([Effect::Hide]));
    Ok(())
}

/// Ctrl-C and Ctrl-D mean interrupt and end of input, so they end a
/// composition as the hardware keys do (`ends_composition` in the app).
#[test]
fn control_c_and_control_d_end_a_composition() -> Result<()> {
    for text in ["ctrl+c", "ctrl+d"] {
        let rows = with(Sends::Chord(text.into()))?;
        assert_eq!(press(&rows, 1000, NONE, true), did([key(text)?]));
        assert_eq!(press(&rows, 1000, ALT, true), nothing(ALT));
    }
    Ok(())
}

/// A press waits in a queue, so its key may be gone when it is read.
#[test]
fn a_press_of_a_key_that_is_gone_does_nothing() -> Result<()> {
    let mut rows = with(snippet("rm -rf build", true))?;
    rows.apply(Edit::DeleteCustom(1000))?;
    rows.apply(Edit::AddCustom(Draft {
        label: "y".into(),
        name: String::new(),
        sends: snippet("other", true),
    }))?;
    for id in [1000, 23, 99, 120, 999, 1002, MORE_ID] {
        assert_eq!(press(&rows, id, CTRL, false), nothing(CTRL), "{id}");
    }
    Ok(())
}

/// Snippets can be private: debug output never has their text.
#[test]
fn debug_output_has_no_snippet_text() -> Result<()> {
    let sends = snippet("hunter2\nhunter2", true);
    let draft = Draft {
        label: "pw".into(),
        name: "login".into(),
        sends: sends.clone(),
    };
    let rows = with(sends)?;
    let press = press(&rows, 1000, NONE, false);
    assert_eq!(press.effects.len(), 2);
    let printed = format!(
        "{rows:?} {press:?} {draft:?} {:?}",
        Edit::AddCustom(draft.clone())
    );
    assert!(!printed.contains("hunter2"), "{printed}");
    assert!(printed.contains("15 bytes"), "{printed}");
    Ok(())
}
