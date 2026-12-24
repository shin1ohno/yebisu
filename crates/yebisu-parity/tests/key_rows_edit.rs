//! Editing the surfaces and the custom keys.
use yebisu_parity::{
    Error, Result,
    key_rows::{Applied, CustomAction, Draft, Edit, Entry, KeyRows, Sends, Surface, Zone},
};

use Entry::{Arrows, Builtin as B, Custom as C, More};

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

fn keys(rows: &KeyRows, surface: Surface) -> Vec<Entry> {
    rows.entries(surface, Zone::Keys)
}

fn menu(rows: &KeyRows, surface: Surface) -> Vec<Entry> {
    rows.entries(surface, Zone::Menu)
}

fn insert(surface: Surface, entry: Entry, zone: Zone, index: usize) -> Edit {
    Edit::Insert {
        surface,
        entry,
        zone,
        index,
    }
}

fn move_to(surface: Surface, entry: Entry, zone: Zone, index: usize) -> Edit {
    Edit::Move {
        surface,
        entry,
        zone,
        index,
    }
}

/// `edit` is refused with `error` and leaves `rows` as they were.
fn refused(rows: &mut KeyRows, edit: Edit, error: Error) {
    let before = rows.clone();
    assert_eq!(rows.apply(edit), Err(error));
    assert_eq!(*rows, before);
}

#[test]
fn a_moved_key_stands_at_the_asked_place() -> Result<()> {
    let mut rows = KeyRows::default();
    let bar = Surface::Bar;
    assert_eq!(
        rows.apply(move_to(bar, B(3), Zone::Keys, 0))?,
        Applied::Changed
    );
    assert_eq!(
        keys(&rows, bar),
        [B(3), B(0), B(1), B(2), Arrows, B(15), More]
    );
    rows.apply(move_to(bar, B(3), Zone::Keys, 2))?;
    assert_eq!(
        keys(&rows, bar),
        [B(0), B(1), B(3), B(2), Arrows, B(15), More]
    );
    // Past the end is the end.
    rows.apply(move_to(bar, B(0), Zone::Keys, usize::MAX))?;
    assert_eq!(
        keys(&rows, bar),
        [B(1), B(3), B(2), Arrows, B(15), More, B(0)]
    );
    // The other surfaces keep the default.
    assert!(rows.is_default(Surface::Row) && rows.is_default(Surface::Compact));
    assert!(!rows.is_default(bar));
    Ok(())
}

#[test]
fn a_key_moves_into_the_menu_and_back() -> Result<()> {
    let mut rows = KeyRows::default();
    let row = Surface::Row;
    rows.apply(move_to(row, B(9), Zone::Menu, 1))?;
    assert_eq!(keys(&rows, row).len(), 14);
    assert_eq!(
        menu(&rows, row),
        [B(16), B(9), B(17), B(18), B(19), B(20), B(21)]
    );
    rows.apply(move_to(row, B(9), Zone::Keys, 9))?;
    // Back as it was: the surface follows a later default again.
    assert!(rows.is_default(row));
    assert_eq!(rows, KeyRows::default());
    Ok(())
}

#[test]
fn a_full_row_and_a_full_bar_refuse_one_more_key() -> Result<()> {
    let mut rows = KeyRows::default();
    let (row, bar) = (Surface::Row, Surface::Bar);
    assert_eq!(rows.limit(row, Zone::Keys), 15);
    assert_eq!(rows.limit(bar, Zone::Keys), 7);
    refused(
        &mut rows,
        insert(row, B(100), Zone::Keys, 0),
        Error::Full("the key row"),
    );
    refused(
        &mut rows,
        move_to(row, B(16), Zone::Keys, 0),
        Error::Full("the key row"),
    );
    refused(
        &mut rows,
        insert(bar, B(100), Zone::Keys, 9),
        Error::Full("the shortcuts bar"),
    );
    rows.apply(move_to(row, B(4), Zone::Menu, 0))?;
    rows.apply(insert(row, B(100), Zone::Keys, 14))?;
    assert_eq!(keys(&rows, row).last(), Some(&B(100)));
    Ok(())
}

#[test]
fn a_full_menu_and_a_full_compact_row_refuse_one_more_key() -> Result<()> {
    let mut rows = KeyRows::default();
    let mut added = Vec::new();
    for index in 0..45 {
        let edit = Edit::AddCustom(chord(&index.to_string(), "ctrl+a"));
        added.extend(rows.apply(edit)?.added());
    }
    for (surface, zone, room, full) in [
        (Surface::Row, Zone::Menu, 34, "the ⋯ menu"),
        (Surface::Bar, Zone::Menu, 26, "the ⋯ menu"),
        (Surface::Compact, Zone::Keys, 24, "the compact row"),
    ] {
        let (fits, over) = added.split_at(room);
        for &id in fits {
            rows.apply(insert(surface, C(id), zone, 0))?;
        }
        assert_eq!(rows.entries(surface, zone).len(), 40);
        let next = over.first().copied().unwrap_or_default();
        refused(
            &mut rows,
            insert(surface, C(next), zone, 0),
            Error::Full(full),
        );
    }
    Ok(())
}

#[test]
fn what_cannot_be_placed_is_refused() -> Result<()> {
    let mut rows = KeyRows::default();
    let (row, compact) = (Surface::Row, Surface::Compact);
    let copy = Error::Invalid("a second copy of a key");
    let place = Error::Invalid("this place for the key");
    let missing = Error::Missing("the key");
    refused(&mut rows, insert(row, B(0), Zone::Menu, 0), copy.clone());
    refused(&mut rows, insert(row, B(16), Zone::Menu, 0), copy);
    refused(&mut rows, move_to(row, More, Zone::Menu, 0), place.clone());
    refused(
        &mut rows,
        move_to(row, Arrows, Zone::Menu, 0),
        place.clone(),
    );
    refused(
        &mut rows,
        insert(compact, Arrows, Zone::Keys, 0),
        place.clone(),
    );
    refused(&mut rows, insert(compact, More, Zone::Keys, 0), place);
    for entry in [B(23), B(99), B(u32::MAX), C(1000), C(0)] {
        refused(
            &mut rows,
            insert(compact, entry, Zone::Keys, 0),
            missing.clone(),
        );
    }
    refused(
        &mut rows,
        move_to(row, B(100), Zone::Keys, 0),
        missing.clone(),
    );
    refused(
        &mut rows,
        Edit::Remove {
            surface: row,
            entry: B(11),
        },
        missing,
    );
    Ok(())
}

/// The Available list offers what the surface does not have.
#[test]
fn available_keys_are_those_not_on_the_surface() -> Result<()> {
    let mut rows = KeyRows::default();
    let extra: Vec<_> = (100..=119).map(B).collect();
    assert_eq!(rows.available(Surface::Compact), extra);
    // The row's arrow key is one key; its four arrows can be added alone.
    let arrows = [B(11), B(12), B(13), B(14)];
    assert_eq!(rows.available(Surface::Row), [&arrows[..], &extra].concat());

    rows.apply(Edit::AddCustom(chord("⌃R", "ctrl+r")))?;
    for entry in [B(22), More, Arrows] {
        let surface = Surface::Bar;
        rows.apply(Edit::Remove { surface, entry })?;
    }
    assert_eq!(
        rows.available(Surface::Bar),
        [&arrows[..], &[B(22), Arrows, More], &extra, &[C(1000)]].concat()
    );
    Ok(())
}

#[test]
fn custom_ids_start_at_1000_and_are_never_used_again() -> Result<()> {
    let mut rows = KeyRows::default();
    assert_eq!(
        rows.apply(Edit::AddCustom(chord("⌃R", "ctrl+r")))?,
        Applied::Added(1000)
    );
    assert_eq!(
        rows.apply(Edit::AddCustom(text("st", "git status", true)))?,
        Applied::Added(1001)
    );
    rows.apply(insert(Surface::Compact, C(1001), Zone::Keys, 0))?;
    rows.apply(insert(Surface::Row, C(1001), Zone::Menu, 0))?;
    rows.apply(Edit::DeleteCustom(1001))?;
    // Deleting takes the key off every surface.
    assert!(rows.is_default(Surface::Compact) && rows.is_default(Surface::Row));
    assert_eq!(rows.custom(1001), None);
    refused(
        &mut rows,
        Edit::DeleteCustom(1001),
        Error::Missing("the key"),
    );
    let id = rows.apply(Edit::AddCustom(chord("⌃L", "ctrl+l")))?.added();
    assert_eq!(id, Some(1002));
    // Not even after Reset.
    rows.apply(Edit::DeleteCustom(1002))?;
    rows.apply(Edit::ResetAll)?;
    let id = rows.apply(Edit::AddCustom(chord("⌃L", "ctrl+l")))?.added();
    assert_eq!(id, Some(1003));
    Ok(())
}

#[test]
fn an_updated_key_keeps_its_id_and_its_places() -> Result<()> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::AddCustom(chord("⌃R", "ctrl+r")))?;
    rows.apply(insert(Surface::Row, C(1000), Zone::Menu, 2))?;
    let update = |draft| Edit::UpdateCustom { id: 1000, draft };
    assert_eq!(
        rows.apply(update(text("ls", "ls -la", true)))?,
        Applied::Changed
    );
    assert_eq!(menu(&rows, Surface::Row).get(2), Some(&C(1000)));
    assert_eq!(rows.custom(1000).map(|key| key.label()), Some("ls"));
    assert_eq!(
        rows.apply(update(text("ls", "ls -la", true)))?,
        Applied::Nothing
    );
    refused(
        &mut rows,
        update(chord("x", "hyper+x")),
        Error::Invalid("the key chord"),
    );
    refused(
        &mut rows,
        Edit::UpdateCustom {
            id: 1001,
            draft: chord("⌃R", "ctrl+r"),
        },
        Error::Missing("the key"),
    );
    Ok(())
}

#[test]
fn the_editor_reads_back_what_was_saved() -> Result<()> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::AddCustom(chord(" ", " Control+R ")))?;
    rows.apply(Edit::AddCustom(text(" st ", "git\r\nstatus\r", false)))?;
    rows.apply(Edit::AddCustom(chord("", "shift+a")))?;
    let drafts: Vec<_> = rows.custom_keys().filter_map(|key| key.draft()).collect();
    let named = |mut draft: Draft, label: &str, name: &str| {
        draft.label = label.into();
        draft.name = name.into();
        draft
    };
    assert_eq!(
        drafts,
        [
            // Blank names come from the chord, for the bar and VoiceOver.
            named(chord("", "ctrl+shift+r"), "⌃⇧R", "Control Shift R"),
            named(text("", "git\nstatus\n", false), "st", "st"),
            // Shift and a letter is typing, so it is kept as text.
            named(text("", "A", false), "A", "A"),
        ]
    );
    assert!(matches!(
        rows.custom(1002).map(|key| key.action()),
        Some(CustomAction::Text { .. })
    ));
    Ok(())
}

#[test]
fn a_custom_key_must_be_drawable_and_sendable() {
    let mut rows = KeyRows::default();
    let name = |name: &str| Draft {
        name: name.into(),
        ..chord("x", "ctrl+x")
    };
    for (draft, error) in [
        (text("", "ls", false), Error::Invalid("the key label")),
        (text("  ", "ls", false), Error::Invalid("the key label")),
        // Nothing to see: a zero width space.
        (chord("\u{200b}", "ctrl+a"), Error::Invalid("the key label")),
        (chord("a\nb", "ctrl+a"), Error::Invalid("the key label")),
        (
            chord("a\u{202e}b", "ctrl+a"),
            Error::Invalid("the key label"),
        ),
        (
            chord("123456789", "ctrl+a"),
            Error::TooLarge {
                what: "the key label",
                limit: 8,
            },
        ),
        (
            chord("コミットする", "ctrl+a"),
            Error::TooLarge {
                what: "the key label",
                limit: 8,
            },
        ),
        // One cell wide, but hundreds of marks high.
        (
            chord(&format!("a{}", "\u{301}".repeat(500)), "ctrl+a"),
            Error::TooLarge {
                what: "the key label",
                limit: 8,
            },
        ),
        (name("a\u{1b}[31m"), Error::Invalid("the key name")),
        (name("\u{2066}x"), Error::Invalid("the key name")),
        // It would be an empty line in the ⋯ menu.
        (name("\u{200b}"), Error::Invalid("the key name")),
        // A line separator breaks a label as a line feed does.
        (
            chord("a\u{2028}b", "ctrl+a"),
            Error::Invalid("the key label"),
        ),
        (name("a\u{2029}b"), Error::Invalid("the key name")),
        (
            name(&"n".repeat(257)),
            Error::TooLarge {
                what: "the key name",
                limit: 256,
            },
        ),
        (chord("x", ""), Error::Invalid("the key chord")),
        (text("x", "", true), Error::Invalid("the key text")),
        (
            text("x", "a\u{1b}[31mb", true),
            Error::Invalid("the key text"),
        ),
        (text("x", "a\0", true), Error::Invalid("the key text")),
        (text("x", "a\u{85}", true), Error::Invalid("the key text")),
        (
            text("x", &"t".repeat(4097), true),
            Error::TooLarge {
                what: "the key text",
                limit: 4096,
            },
        ),
        (
            text("x", &"t".repeat(10_000_000), true),
            Error::TooLarge {
                what: "the key text",
                limit: 4096,
            },
        ),
    ] {
        refused(&mut rows, Edit::AddCustom(draft), error);
    }
}

#[test]
fn labels_in_any_script_fit_by_their_cells() -> Result<()> {
    let mut rows = KeyRows::default();
    for label in ["12345678", "コミット", "שלום", "مرحبا", "👨‍👩‍👧‍👦🇯🇵", "⌃⌥⇧⌘PgDn"]
    {
        let id = rows.apply(Edit::AddCustom(chord(label, "ctrl+a")))?.added();
        let saved = id.and_then(|id| rows.custom(id));
        assert_eq!(saved.map(|key| key.label()), Some(label));
    }
    // Every chord's own label fits, so a blank label is always possible.
    for key in ["pageup", "home", "insert", "f24", "space", "あ", "🐑"] {
        rows.apply(Edit::AddCustom(chord(
            "",
            &format!("ctrl+alt+shift+cmd+{key}"),
        )))?;
    }
    // CRLF counts as one: the limit is on what is kept.
    rows.apply(Edit::AddCustom(text("x", &"\r\n".repeat(4096), false)))?;
    Ok(())
}

#[test]
fn a_65th_custom_key_is_refused() -> Result<()> {
    let mut rows = KeyRows::default();
    for _ in 0..64 {
        rows.apply(Edit::AddCustom(chord("⌃R", "ctrl+r")))?;
    }
    refused(
        &mut rows,
        Edit::AddCustom(chord("⌃R", "ctrl+r")),
        Error::Full("the list of custom keys"),
    );
    Ok(())
}

/// Every state that an edit reaches can be saved: the file's limit is met
/// when the key is added, not when the app writes the file.
#[test]
fn an_edit_that_could_not_be_saved_is_refused() -> Result<()> {
    let mut rows = KeyRows::default();
    let long = text("x", &"\"".repeat(4096), false);
    let mut added = 0;
    let error = loop {
        match rows.apply(Edit::AddCustom(long.clone())) {
            Ok(_) => added += 1,
            Err(error) => break error,
        }
    };
    assert_eq!(added, 31);
    assert_eq!(
        error,
        Error::TooLarge {
            what: "the key bar file",
            limit: 256 * 1024
        }
    );
    assert!(yebisu_parity::key_rows::encode(&rows)?.len() <= 256 * 1024);
    Ok(())
}

/// Reset puts the surfaces back and keeps the custom keys, which the
/// Available list then offers.
#[test]
fn reset_restores_todays_keys_and_loses_no_custom_key() -> Result<()> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::AddCustom(chord("⌃R", "ctrl+r")))?;
    for surface in Surface::ALL {
        rows.apply(insert(surface, C(1000), Zone::Menu, 0))?;
        assert!(!rows.is_default(surface));
    }
    rows.apply(Edit::ResetSurface(Surface::Row))?;
    assert!(rows.is_default(Surface::Row) && !rows.is_default(Surface::Bar));
    rows.apply(Edit::ResetAll)?;
    for surface in Surface::ALL {
        assert!(rows.is_default(surface));
        assert_eq!(rows.available(surface).last(), Some(&C(1000)));
    }
    assert_eq!(rows.apply(Edit::ResetAll)?, Applied::Nothing);
    Ok(())
}

/// Many edits in a fixed random order: a refused one changes nothing, no key
/// is on a surface twice or lost, and every state survives the file.
#[test]
fn any_order_of_edits_keeps_the_rules() -> Result<()> {
    let mut rows = KeyRows::default();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 33).unwrap_or(0) % below
    };
    let (mut done, mut refused) = (0, 0);
    for _ in 0..1500 {
        let surface = Surface::ALL[random(3)];
        let zone = [Zone::Keys, Zone::Menu][random(2)];
        let index = random(20);
        let mut pool = rows.available(surface);
        pool.extend(keys(&rows, surface));
        pool.extend(menu(&rows, surface));
        pool.extend([B(50), C(1), C(1003)]);
        let entry = pool[random(pool.len())];
        let edit = match random(20) {
            0 => Edit::AddCustom(text("t", "a\nb", true)),
            1 => Edit::AddCustom(chord("", "alt+b")),
            2 => Edit::DeleteCustom(1000 + u32::try_from(random(40)).unwrap_or(0)),
            3 if random(10) == 0 => Edit::ResetSurface(surface),
            4..=7 => Edit::Remove { surface, entry },
            8..=13 => move_to(surface, entry, zone, index),
            _ => insert(surface, entry, zone, index),
        };
        let before = rows.clone();
        let placed = match &edit {
            Edit::Move { .. } | Edit::Insert { .. } => Some((surface, entry, zone, index)),
            _ => None,
        };
        if rows.apply(edit).is_err() {
            refused += 1;
            assert_eq!(rows, before);
            continue;
        }
        done += 1;
        if let Some((surface, entry, zone, index)) = placed {
            let list = rows.entries(surface, zone);
            let place = index.min(list.len() - 1);
            assert_eq!(list.get(place), Some(&entry));
        }
        for surface in Surface::ALL {
            let mut on = keys(&rows, surface);
            assert!(on.len() <= rows.limit(surface, Zone::Keys));
            on.extend(menu(&rows, surface));
            // On the surface or available, and never both.
            on.extend(rows.available(surface));
            let count = on.len();
            on.sort_unstable();
            on.dedup();
            assert_eq!(on.len(), count);
            let shared = if surface == Surface::Compact { 43 } else { 45 };
            assert_eq!(count, shared + rows.custom_keys().count());
        }
        let file = yebisu_parity::key_rows::encode(&rows)?;
        assert_eq!(yebisu_parity::key_rows::decode(&file)?, rows);
    }
    assert!(
        done > 500 && refused > 200,
        "{done} done, {refused} refused"
    );
    Ok(())
}
