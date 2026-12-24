//! The Shift latch: a key that a person can add, for the arrows and Tab as
//! well as for a letter.
use yebisu_parity::{
    Result,
    key_rows::{
        Chord, Edit, Effect, Entry, Item, KeyRows, Mods, Snippet, Surface, Zone, latched, press,
        shifted, view,
    },
};

const SHIFT_KEY: u32 = 120;
const NONE: Mods = Mods::NONE;
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const CTRL: Mods = Mods { ctrl: true, ..NONE };

/// Issue 2077: Shift with an arrow, with Tab and with another latch.
#[test]
fn issue_2077_the_shift_latch_goes_to_the_next_key_and_is_spent() -> Result<()> {
    let rows = KeyRows::default();
    let latched = press(&rows, SHIFT_KEY, NONE, false);
    assert_eq!((latched.latch, latched.effects.len()), (SHIFT, 0));
    assert_eq!(press(&rows, SHIFT_KEY, SHIFT, false).latch, NONE);
    let both = press(&rows, SHIFT_KEY, CTRL, false).latch;
    for (id, latch, keys) in [
        (11, SHIFT, "shift+left"),
        (3, SHIFT, "shift+tab"),
        (14, both, "ctrl+shift+right"),
        (100, SHIFT, "shift+pageup"),
    ] {
        let press = press(&rows, id, latch, false);
        assert_eq!(press.latch, NONE, "{keys}");
        assert_eq!(press.effects, [Effect::Key(Chord::parse(keys)?)], "{keys}");
    }
    Ok(())
}

/// The terminal has no key for Shift with a symbol: it is the other symbol,
/// also with another modifier, as a hardware press names it.
#[test]
fn shift_with_a_symbol_key_types_the_other_symbol() -> Result<()> {
    let rows = KeyRows::default();
    for (id, latch, effect) in [
        (20, SHIFT, Effect::Commit(Snippet::new("?")?)),
        (21, SHIFT, Effect::Commit(Snippet::new("_")?)),
        (18, SHIFT, Effect::Commit(Snippet::new("|")?)),
        (7, SHIFT.union(CTRL), Effect::Key(Chord::parse("ctrl+{")?)),
    ] {
        assert_eq!(press(&rows, id, latch, false).effects, [effect], "{id}");
    }
    Ok(())
}

#[test]
fn a_typed_letter_becomes_its_capital_and_a_longer_text_is_left_alone() {
    for (typed, expected) in [
        ("a", Some("A")),
        ("A", Some("A")),
        ("1", Some("!")),
        (" ", Some(" ")),
        ("あ", Some("あ")),
        ("ß", Some("ß")),
        ("ab", None),
        ("", None),
        ("\n", None),
        ("\u{1}", None),
    ] {
        assert_eq!(shifted(typed).as_deref(), expected, "{typed:?}");
    }
}

/// The software keyboard's letter under the bar's latch.
#[test]
fn a_typed_character_under_a_latch_is_named_as_a_hardware_press() -> Result<()> {
    let ctrl_shift = SHIFT.union(CTRL);
    for (typed, latch, expected) in [
        ("c", CTRL, Some("ctrl+c")),
        ("P", CTRL, Some("ctrl+shift+p")),
        ("p", ctrl_shift, Some("ctrl+shift+p")),
        ("[", ctrl_shift, Some("ctrl+{")),
        (" ", CTRL, Some("ctrl+space")),
        ("ab", CTRL, None),
        ("\n", CTRL, None),
        ("", CTRL, None),
    ] {
        let expected = expected.map(Chord::parse).transpose()?;
        assert_eq!(latched(typed, latch), expected, "{typed:?}");
    }
    Ok(())
}

#[test]
fn the_key_is_drawn_latched() -> Result<()> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::Remove {
        surface: Surface::Row,
        entry: Entry::Builtin(10),
    })?;
    rows.apply(Edit::Insert {
        surface: Surface::Row,
        entry: Entry::Builtin(SHIFT_KEY),
        zone: Zone::Keys,
        index: 0,
    })?;
    for (latch, expected) in [(SHIFT, vec!["shift"]), (CTRL, vec!["ctrl"]), (NONE, vec![])] {
        let view = view(&rows, Surface::Row, latch);
        let selected: Vec<_> = view
            .items()
            .filter_map(|item| match item {
                Item::Key(key) if key.selected => Some(key.name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(selected, expected);
    }
    Ok(())
}
