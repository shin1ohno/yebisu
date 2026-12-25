//! The Key bar page's rules: where a key goes, and what the editor saves.
use super::*;
use yebisu_parity::key_rows::{Applied, CustomAction};

fn names(rows: &KeyRows, surface: Surface, zone: Zone) -> Vec<String> {
    rows.entries(surface, zone)
        .into_iter()
        .map(|entry| face(rows, entry).0)
        .collect()
}

fn apply(rows: &mut KeyRows, edit: Edit) -> Applied {
    rows.apply(edit).unwrap_or_else(|error| panic!("{error}"))
}

fn add(rows: &mut KeyRows, page: &PageState, entry: Entry) {
    let edit = page.add(rows, entry);
    apply(rows, edit);
}

fn select(surface: Surface, name: &str) -> PageState {
    let entry = match name {
        "arrows" => Entry::Arrows,
        "more" => Entry::More,
        name => Entry::Builtin(catalog::id_of(name).unwrap_or_else(|| panic!("{name}"))),
    };
    PageState {
        selected: Some(entry),
        ..PageState::at(surface)
    }
}

#[test]
fn a_key_moves_one_place_and_stops_at_the_ends() {
    let mut rows = KeyRows::default();
    let page = select(Surface::Bar, "alt");
    let edit = page.step(&rows, true).unwrap_or_else(|| panic!("right"));
    apply(&mut rows, edit);
    let expected = ["ctrl", "esc", "alt", "tab", "← ↑ ↓ →", "⌘", "⋯"];
    assert_eq!(names(&rows, Surface::Bar, Zone::Keys), expected);
    for right in [false, false] {
        let edit = page.step(&rows, right).unwrap_or_else(|| panic!("left"));
        apply(&mut rows, edit);
    }
    assert_eq!(names(&rows, Surface::Bar, Zone::Keys)[0], "alt");
    assert_eq!(page.step(&rows, false), None);
    assert_eq!(select(Surface::Bar, "more").step(&rows, true), None);
    // A key that is not on this surface has no place to move from.
    assert_eq!(select(Surface::Bar, "page-up").step(&rows, true), None);
}

#[test]
fn a_key_goes_into_the_menu_and_back_but_the_menu_does_not() {
    let mut rows = KeyRows::default();
    let page = select(Surface::Row, "caret");
    let edit = page.across(&rows).unwrap_or_else(|| panic!("into ⋯"));
    apply(&mut rows, edit);
    assert_eq!(
        names(&rows, Surface::Row, Zone::Menu)
            .last()
            .map(String::as_str),
        Some("^")
    );
    let edit = page.across(&rows).unwrap_or_else(|| panic!("out of ⋯"));
    apply(&mut rows, edit);
    assert_eq!(
        names(&rows, Surface::Row, Zone::Keys)
            .last()
            .map(String::as_str),
        Some("^")
    );
    for name in ["arrows", "more"] {
        assert_eq!(select(Surface::Row, name).across(&rows), None, "{name}");
    }
}

/// ⋯ and Hide stay at the end, where a hand knows them, and a full row does
/// not refuse the key.
#[test]
fn an_added_key_goes_before_the_menu_or_into_it_when_the_row_is_full() {
    let mut rows = KeyRows::default();
    let enter = Entry::Builtin(104);
    let page = PageState::at(Surface::Row);
    add(&mut rows, &page, enter);
    assert_eq!(rows.entries(Surface::Row, Zone::Menu).last(), Some(&enter));

    let mut rows = KeyRows::default();
    let surface = Surface::Row;
    let entry = Entry::Builtin(10);
    apply(&mut rows, Edit::Remove { surface, entry });
    add(&mut rows, &page, enter);
    let keys = names(&rows, Surface::Row, Zone::Keys);
    assert_eq!(keys[keys.len() - 3..], ["enter", "⋯", "hide"]);

    // Beside the selected key, in the list that has it.
    let mut rows = KeyRows::default();
    let page = select(Surface::Compact, "esc");
    add(&mut rows, &page, enter);
    let keys = names(&rows, Surface::Compact, Zone::Keys);
    assert_eq!(keys[..4], ["ctrl", "alt", "esc", "enter"]);
    let page = select(Surface::Row, "paste");
    add(&mut rows, &page, enter);
    assert_eq!(rows.entries(Surface::Row, Zone::Menu)[1], enter);
}

/// The arrow key cannot be in a menu, so a full row says so.
#[test]
fn a_refused_change_says_what_to_do() {
    let mut rows = KeyRows::default();
    let surface = Surface::Row;
    let entry = Entry::Arrows;
    apply(&mut rows, Edit::Remove { surface, entry });
    let entry = Entry::Builtin(104);
    let page = PageState::at(surface);
    add(&mut rows, &page, entry);
    let edit = page.add(&rows, Entry::Arrows);
    let refused = rows.apply(edit);
    let error = refused.err().unwrap_or_else(|| panic!("not refused"));
    assert_eq!(refusal(&error), "The key row is full. Remove a key first.");
}

#[test]
fn every_built_in_key_that_is_on_no_surface_is_offered() {
    let rows = KeyRows::default();
    for surface in Surface::ALL {
        let offers: Vec<_> = rows
            .available(surface)
            .into_iter()
            .map(|entry| face(&rows, entry))
            .collect();
        for name in [
            "pgup", "pgdn", "home", "end", "enter", "F1", "F12", "⇧tab", "shift",
        ] {
            assert!(offers.iter().any(|(label, _)| label == name), "{name}");
        }
        assert!(
            offers.iter().any(|(_, spoken)| spoken == "Compose"),
            "{surface:?}"
        );
    }
}

#[test]
fn every_key_of_the_picker_is_a_key_and_none_is_there_twice() {
    let mut seen = std::collections::BTreeSet::new();
    for key in PICKER.into_iter().flatten() {
        let chord = Chord::new(key, Mods::NONE).unwrap_or_else(|error| panic!("{key}: {error}"));
        assert_eq!(chord.key(), *key);
        assert!(seen.insert(*key), "{key}");
    }
}

fn texts(label: &str, text: &str) -> Texts {
    Texts {
        label: label.into(),
        name: String::new(),
        text: text.into(),
    }
}

#[test]
fn the_editor_saves_a_chord_and_opens_it_again() {
    let mut editor = Editor::new();
    assert!(editor.draft(Texts::default()).is_err(), "no key is picked");
    editor.mods.shift = true;
    editor.key = Some("left".into());
    assert_eq!(editor.chord_label().as_deref(), Some("⇧←"));
    let draft = editor
        .draft(Texts::default())
        .unwrap_or_else(|reason| panic!("{reason}"));
    let mut rows = KeyRows::default();
    let id = apply(&mut rows, Edit::AddCustom(draft)).added();
    let key = id.and_then(|id| rows.custom(id));
    let key = key.unwrap_or_else(|| panic!("no key"));
    assert_eq!((key.label(), key.name()), ("⇧←", "Shift Left arrow"));
    let (again, texts) = Editor::of(key).unwrap_or_else(|| panic!("not usable"));
    assert_eq!(again, Editor { id, ..editor });
    // The label follows the chord, so a change of the key changes it too.
    assert!(texts == Texts::default());
}

#[test]
fn the_editor_saves_a_text_and_asks_for_its_label() {
    let mut editor = Editor {
        kind: Kind::Text,
        enter: true,
        ..Editor::new()
    };
    assert!(editor.draft(texts("st", "")).is_err());
    // The reason has no text: it can be private.
    let refused = editor.draft(texts(" ", "hunter2"));
    assert_eq!(refused.err(), Some("Type a label for the key."));
    // One character is its own label.
    let one = Editor {
        enter: false,
        ..editor.clone()
    };
    assert!(one.draft(texts("", "~")).is_ok());
    assert_eq!(
        editor.take_paste("one line".into()).as_deref(),
        Some("one line")
    );
    assert_eq!(editor.take_paste("one\ntwo\n".into()), None);
    let draft = editor
        .draft(texts("st", "ignored"))
        .unwrap_or_else(|reason| panic!("{reason}"));
    let mut rows = KeyRows::default();
    let id = apply(&mut rows, Edit::AddCustom(draft)).added();
    let key = id.and_then(|id| rows.custom(id));
    let key = key.unwrap_or_else(|| panic!("no key"));
    let CustomAction::Text { text, enter } = key.action() else {
        panic!("not a text");
    };
    assert_eq!((text.as_str(), *enter), ("one\ntwo\n", true));
    let (again, texts) = Editor::of(key).unwrap_or_else(|| panic!("not usable"));
    assert_eq!(again.lines.as_deref(), Some("one\ntwo\n"));
    assert_eq!((texts.label.as_str(), texts.text.as_str()), ("st", ""));
    assert!(!format!("{again:?}").contains("two"));
}

/// What a person would lose with the editor, and nothing else, is asked
/// about.
#[test]
fn an_editor_knows_when_it_holds_unsaved_work() {
    let new = (Editor::new(), Texts::default());
    let unsaved = |editor: &Editor, texts: &Texts| editor.unsaved(texts, &new);
    assert!(!unsaved(&new.0, &new.1));
    let empty_text = Editor {
        kind: Kind::Text,
        enter: true,
        ..Editor::new()
    };
    assert!(!unsaved(&empty_text, &Texts::default()), "only a kind");
    let picked = Editor {
        key: Some("left".into()),
        ..Editor::new()
    };
    assert!(unsaved(&picked, &Texts::default()));
    // The pick is not shown with a text, and still there.
    let hidden = Editor {
        kind: Kind::Text,
        ..picked
    };
    assert!(unsaved(&hidden, &Texts::default()));
    for typed in [texts("st", ""), texts("", "ls")] {
        assert!(unsaved(&new.0, &typed));
    }
    let lines = Editor {
        lines: Some("one\ntwo".into()),
        ..empty_text
    };
    assert!(unsaved(&lines, &Texts::default()));

    // A saved key: everything it does counts, Return too.
    let saved = Editor {
        id: Some(1000),
        kind: Kind::Text,
        ..Editor::new()
    };
    let start = (saved.clone(), texts("st", "ls"));
    assert!(!saved.unsaved(&start.1, &start));
    let enter = Editor {
        enter: true,
        ..saved.clone()
    };
    assert!(enter.unsaved(&start.1, &start));
    assert!(saved.unsaved(&texts("st", "l"), &start));
}
