//! The labels and names that custom keys make themselves.
use yebisu_parity::{
    Error, Result,
    key_rows::{Draft, Edit, KeyRows, Sends},
};

fn chord(label: &str, chord: &str) -> Draft {
    Draft {
        label: label.into(),
        name: String::new(),
        sends: Sends::Chord(chord.into()),
    }
}

fn text(label: &str, text: &str, enter: bool) -> Draft {
    Draft {
        label: label.into(),
        name: String::new(),
        sends: Sends::Text {
            text: text.into(),
            enter,
        },
    }
}

/// The editor opens a key with the label and name that its chord made. A new
/// chord must not leave them: the key would say ⌃R and send ⌃T.
#[test]
fn a_new_chord_makes_a_new_label_unless_a_person_wrote_one() -> Result<()> {
    let mut rows = KeyRows::default();
    let mut faces = |first: Draft, sends: Sends, label: Option<&str>| -> Result<_> {
        let id = rows.apply(Edit::AddCustom(first))?.added();
        let id = id.unwrap_or_default();
        let mut draft = rows.custom(id).and_then(|key| key.draft());
        if let Some(draft) = &mut draft {
            draft.sends = sends;
            draft.label = label.map_or(draft.label.clone(), Into::into);
        }
        let draft = draft.ok_or(Error::Missing("the draft"))?;
        rows.apply(Edit::UpdateCustom { id, draft })?;
        let key = rows.custom(id).ok_or(Error::Missing("the key"))?;
        Ok((key.label().to_owned(), key.name().to_owned()))
    };
    let named = |label, name: &str| Draft {
        name: name.into(),
        ..chord(label, "ctrl+r")
    };
    let to = |spelling: &str| chord("", spelling).sends;
    let ls = || text("", "ls", true).sends;
    for (first, sends, label, expected) in [
        (chord("", "ctrl+r"), to("ctrl+t"), None, ("⌃T", "Control T")),
        (chord("", "ctrl+r"), to("shift+a"), None, ("A", "A")),
        (chord("", "shift+a"), to("alt+b"), None, ("⌥B", "Option B")),
        (chord("", "space"), to("a"), None, ("a", "a")),
        // What a person wrote stays.
        (named("hist", ""), to("ctrl+t"), None, ("hist", "Control T")),
        (named("", "History"), to("ctrl+t"), None, ("⌃T", "History")),
        (named("a", "b"), to("ctrl+t"), None, ("a", "b")),
        (
            chord("", "ctrl+r"),
            to("ctrl+t"),
            Some("hist"),
            ("hist", "Control T"),
        ),
        // A snippet makes no label, so the old one stays until it is changed.
        (chord("", "ctrl+r"), ls(), None, ("⌃R", "⌃R")),
        (chord("", "ctrl+r"), to("\u{301}"), None, ("⌃R", "⌃R")),
        // A name that was only the label follows the label.
        (text("st", "ls", true), ls(), Some("gs"), ("gs", "gs")),
    ] {
        let case = format!("{first:?} {sends:?}");
        let (label, name) = faces(first, sends, label)?;
        assert_eq!((label.as_str(), name.as_str()), expected, "{case}");
    }
    Ok(())
}

/// One character is its own label, as on today's symbol keys. More text can
/// be private, and with Return it is an answer that needs a word.
#[test]
fn a_single_character_labels_itself() -> Result<()> {
    let mut rows = KeyRows::default();
    let face = |rows: &KeyRows, id| {
        let key = rows.custom(id)?;
        Some((key.label().to_owned(), key.name().to_owned()))
    };
    rows.apply(Edit::AddCustom(text("", "|", false)))?;
    rows.apply(Edit::AddCustom(text("", " ", false)))?;
    assert_eq!(face(&rows, 1000), Some(("|".into(), "|".into())));
    assert_eq!(face(&rows, 1001), Some(("␣".into(), "Space".into())));
    for draft in [
        text("", "y", true),
        text("", "\t", false),
        text("", "ls", false),
    ] {
        assert_eq!(
            rows.apply(Edit::AddCustom(draft)),
            Err(Error::Invalid("the key label"))
        );
    }
    Ok(())
}

/// The byte limits themselves still fit.
#[test]
fn a_label_and_a_name_at_their_limits_are_kept() -> Result<()> {
    let mut rows = KeyRows::default();
    // One cell and 63 marks of two bytes, then one byte more.
    let marks = |cell: &str| format!("{cell}{}", "\u{301}".repeat(63));
    let named = |label: String, name: usize| Draft {
        name: "n".repeat(name),
        ..chord(&label, "ctrl+a")
    };
    rows.apply(Edit::AddCustom(named(marks("é"), 256)))?;
    let limit = |what, limit| Err(Error::TooLarge { what, limit });
    assert_eq!(
        rows.apply(Edit::AddCustom(named(marks("éa"), 1))),
        limit("the key label", 8)
    );
    assert_eq!(
        rows.apply(Edit::AddCustom(named("x".into(), 257))),
        limit("the key name", 256)
    );
    Ok(())
}
