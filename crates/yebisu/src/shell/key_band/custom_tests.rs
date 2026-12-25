//! The key bar with keys that a person added: chords, snippets, the extra
//! keys and the Shift latch, from the press that herdr-uikit's stream
//! delivers to what the peer receives.
use super::{
    bar_tests::{docked_terminal, down, selected},
    tests::{float_keyboard, press_row_key, received, wait_for_terminal},
    *,
};
use crate::palette::tests::support::{Wire, connected};
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{ClientKeyCode, ClientPaneInputEvent};
use std::time::{Duration, Instant};
use yebisu_parity::key_rows::{
    Applied, Draft, EDIT_ID, Edit, Entry, KeyRows, Sends, Surface, Zone, catalog, decode, encode,
};

const SHIFT: u8 = 1;
const CTRL: u8 = 2;
const ALT: u8 = 4;

fn chord(keys: &str) -> Sends {
    Sends::Chord(keys.into())
}

fn text(text: &str, enter: bool) -> Sends {
    Sends::Text {
        text: text.into(),
        enter,
    }
}

fn apply(rows: &mut KeyRows, edit: Edit) -> Applied {
    rows.apply(edit)
        .unwrap_or_else(|error| panic!("the edit was refused: {error}"))
}

/// Today's keys and one custom key for each of `sends`, as the file gives
/// them back; and the custom keys' ids.
fn custom(sends: impl IntoIterator<Item = Sends>) -> (KeyRows, Vec<u32>) {
    let mut rows = KeyRows::default();
    let ids = sends
        .into_iter()
        .map(|sends| {
            let draft = Draft {
                label: "key".into(),
                name: String::new(),
                sends,
            };
            apply(&mut rows, Edit::AddCustom(draft))
                .added()
                .unwrap_or_else(|| panic!("no id"))
        })
        .collect();
    let rows = encode(&rows)
        .and_then(|bytes| decode(&bytes))
        .unwrap_or_else(|error| panic!("the file: {error}"));
    (rows, ids)
}

fn install_rows(view: &Entity<Smoke>, cx: &mut VisualTestContext, rows: KeyRows) {
    view.update(cx, |app, cx| {
        app.shell.frame.key_rows = rows.into();
        cx.notify();
    });
    cx.run_until_parked();
}

fn press(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: u32) {
    view.update_in(cx, |app, window, cx| app.press_bar_key(id, window, cx));
    cx.run_until_parked();
}

fn typed(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.into())
}

/// Issue 2077: Shift, Ctrl and Alt in one tap, and as a latch.
#[gpui::test]
fn issue_2077_chords_with_shift_and_ctrl_are_one_tap(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (mut rows, ids) = custom([
        chord("shift+left"),
        chord("shift+right"),
        chord("ctrl+]"),
        chord("ctrl+alt+shift+end"),
    ]);
    let shift = catalog::id_of("shift").unwrap_or_else(|| panic!("no Shift key"));
    let surface = Surface::Row;
    let entry = Entry::Builtin(10);
    apply(&mut rows, Edit::Remove { surface, entry });
    let entry = Entry::Builtin(shift);
    let (zone, index) = (Zone::Keys, 2);
    apply(
        &mut rows,
        Edit::Insert {
            surface,
            entry,
            zone,
            index,
        },
    );
    install_rows(&view, cx, rows);
    for (id, code, modifiers) in [
        (ids[0], ClientKeyCode::Left, SHIFT),
        (ids[1], ClientKeyCode::Right, SHIFT),
        (ids[2], ClientKeyCode::Char(']'), CTRL),
        (ids[3], ClientKeyCode::End, SHIFT | CTRL | ALT),
    ] {
        press(&view, cx, id);
        assert_eq!(received(&replies), down(code, modifiers), "{id}");
    }

    press(&view, cx, shift);
    assert_eq!(selected(&view, cx), ["shift"]);
    press_row_key(&view, cx, "left");
    assert_eq!(received(&replies), down(ClientKeyCode::Left, SHIFT));
    assert_eq!(selected(&view, cx), Vec::<&str>::new());
    press_row_key(&view, cx, "left");
    assert_eq!(received(&replies), down(ClientKeyCode::Left, 0));
}

/// The same on Herdr 2, whose terminal gets the bytes.
#[gpui::test]
fn issue_2077_the_bytes_reach_a_herdr_2_terminal(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    // A latch lasts while a software keyboard shows the keys.
    float_keyboard(&view, cx);
    wait_for_terminal(&view, cx);
    let (rows, ids) = custom([
        chord("shift+left"),
        chord("shift+right"),
        chord("ctrl+]"),
        text("git status", true),
    ]);
    install_rows(&view, cx, rows);
    for id in ids {
        press(&view, cx, id);
    }
    press_row_key(&view, cx, "shift");
    press_row_key(&view, cx, "left");
    let expected = "\u{1b}[1;2D\u{1b}[1;2C\u{1d}git status\r\u{1b}[1;2D";
    let Wire::Core(wire) = wire else {
        panic!("not a Herdr 2 peer");
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut bytes = Vec::new();
    while bytes.len() < expected.len() && Instant::now() < deadline {
        view.update(cx, |app, cx| app.poll_terminal(cx));
        cx.run_until_parked();
        for (_, sent) in wire.try_iter() {
            bytes.extend(sent);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(String::from_utf8_lossy(&bytes), expected);
}

/// The latch goes to the software keyboard's next letter as well. There is
/// no key for Shift with a letter, so the capital is typed.
#[gpui::test]
fn the_shift_latch_types_one_capital(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    press_row_key(&view, cx, "shift");
    cx.simulate_input("a");
    assert_eq!(received(&replies), typed("A"));
    cx.simulate_input("a");
    assert_eq!(received(&replies), typed("a"));
    press_row_key(&view, cx, "shift");
    press_row_key(&view, cx, "ctrl");
    cx.simulate_input("p");
    assert_eq!(
        received(&replies),
        down(ClientKeyCode::Char('p'), SHIFT | CTRL)
    );
    // The bar's own [ becomes Ctrl-{, as a hardware keyboard presses it.
    press_row_key(&view, cx, "shift");
    press_row_key(&view, cx, "ctrl");
    press_row_key(&view, cx, "bracket-left");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('{'), CTRL));
}

/// "Option key: Native", the default, is for the hardware key: a key that
/// says ⌥B must not send nothing.
#[gpui::test]
fn an_alt_letter_arrives_although_the_option_key_types(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    assert!(!view.read_with(cx, |app, _| app.terminal.input.options.option_alt));
    let (rows, ids) = custom([chord("alt+b"), chord("alt+shift+b")]);
    install_rows(&view, cx, rows);
    press(&view, cx, ids[0]);
    assert_eq!(received(&replies), down(ClientKeyCode::Char('b'), ALT));
    press(&view, cx, ids[1]);
    assert_eq!(
        received(&replies),
        down(ClientKeyCode::Char('B'), ALT | SHIFT)
    );
}

#[gpui::test]
fn a_snippet_is_typed_and_then_return_is_a_key(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (rows, ids) = custom([
        text("git status", true),
        text("git log", false),
        text("one\ntwo", true),
        text("|", false),
    ]);
    install_rows(&view, cx, rows);
    let enter = down(ClientKeyCode::Enter, 0);
    press(&view, cx, ids[0]);
    assert_eq!(received(&replies), typed("git status"));
    assert_eq!(received(&replies), enter);
    press(&view, cx, ids[1]);
    assert_eq!(received(&replies), typed("git log"));
    // Lines arrive as one paste, so that a shell runs none of them early.
    press(&view, cx, ids[2]);
    assert_eq!(
        received(&replies),
        ClientPaneInputEvent::Paste("one\ntwo".into())
    );
    assert_eq!(received(&replies), enter);
    // One character is a key: it takes a latch, which a snippet only spends.
    press_row_key(&view, cx, "ctrl");
    press(&view, cx, ids[3]);
    assert_eq!(received(&replies), down(ClientKeyCode::Char('|'), CTRL));
    assert_eq!(selected(&view, cx), Vec::<&str>::new());
    press_row_key(&view, cx, "ctrl");
    assert_eq!(selected(&view, cx), ["ctrl"]);
    press(&view, cx, ids[1]);
    assert_eq!(received(&replies), typed("git log"));
    assert_eq!(selected(&view, cx), Vec::<&str>::new());
}

/// Return after a text that did not arrive would run whatever is there. The
/// fence after a discarded composition refuses text, and takes a key.
#[gpui::test]
fn return_is_not_sent_after_a_refused_snippet(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (rows, ids) = custom([text("git status", true), text("one\ntwo", true)]);
    install_rows(&view, cx, rows);
    view.update_in(cx, |app, window, cx| {
        app.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
        app.unmark_text(window, cx);
        assert!(app.terminal.input.commit("fixture").is_none(), "no fence");
    });
    for id in ids {
        press(&view, cx, id);
        press_row_key(&view, cx, "esc");
        assert_eq!(received(&replies), down(ClientKeyCode::Esc, 0), "{id}");
    }
}

/// A press waits in herdr-uikit's queue while a key is deleted.
#[gpui::test]
fn a_press_of_a_deleted_key_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (mut rows, ids) = custom([text("rm -r build", true)]);
    apply(&mut rows, Edit::DeleteCustom(ids[0]));
    let draft = Draft {
        label: "new".into(),
        name: String::new(),
        sends: text("ls", true),
    };
    let added = apply(&mut rows, Edit::AddCustom(draft)).added();
    install_rows(&view, cx, rows);
    press(&view, cx, ids[0]);
    press(&view, cx, 999);
    press_row_key(&view, cx, "esc");
    assert_eq!(received(&replies), down(ClientKeyCode::Esc, 0));
    let Some(added) = added else { panic!("no id") };
    press(&view, cx, added);
    assert_eq!(received(&replies), typed("ls"));
}

/// Device check K7: no key of the bar changes marked text.
#[gpui::test]
fn a_custom_key_changes_nothing_while_japanese_is_composed(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (rows, ids) = custom([
        text("git status", true),
        chord("shift+left"),
        text("one\ntwo", false),
        chord("ctrl+c"),
    ]);
    install_rows(&view, cx, rows);
    view.update_in(cx, |app, window, cx| {
        app.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx);
    });
    press_row_key(&view, cx, "ctrl");
    for id in &ids[..3] {
        press(&view, cx, *id);
        let marked = view.read_with(cx, |app, _| app.terminal.input.composition.text.clone());
        assert_eq!(marked, "にほん", "{id}");
        assert_eq!(selected(&view, cx), ["ctrl"], "{id}");
    }
    // Interrupt is never an edit of the marked text.
    press_row_key(&view, cx, "ctrl");
    press(&view, cx, ids[3]);
    assert_eq!(received(&replies), down(ClientKeyCode::Char('c'), CTRL));
}

#[gpui::test]
fn the_keys_a_person_can_add_reach_the_peer(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    for (name, code, modifiers) in [
        ("page-up", ClientKeyCode::PageUp, 0),
        ("page-down", ClientKeyCode::PageDown, 0),
        ("home", ClientKeyCode::Home, 0),
        ("end", ClientKeyCode::End, 0),
        ("enter", ClientKeyCode::Enter, 0),
        ("forward-delete", ClientKeyCode::Delete, 0),
        ("f1", ClientKeyCode::F(1), 0),
        ("f12", ClientKeyCode::F(12), 0),
        ("shift-tab", ClientKeyCode::BackTab, SHIFT),
    ] {
        press_row_key(&view, cx, name);
        assert_eq!(received(&replies), down(code, modifiers), "{name}");
    }
    press_row_key(&view, cx, "ctrl");
    press_row_key(&view, cx, "page-up");
    assert_eq!(received(&replies), down(ClientKeyCode::PageUp, CTRL));
}

#[gpui::test]
fn a_command_chord_runs_the_shortcut(cx: &mut TestAppContext) {
    let (view, cx, _replies) = docked_terminal(cx);
    cx.update(|window, _| window.activate_window());
    let (rows, ids) = custom([chord("cmd+/")]);
    install_rows(&view, cx, rows);
    press(&view, cx, ids[0]);
    assert!(view.read_with(cx, |app, _| app.actions.palette.is_open()));
}

/// The row, the bar and the compact row draw what the configuration says.
#[gpui::test]
fn every_surface_draws_the_person_s_keys(cx: &mut TestAppContext) {
    let (view, cx, _replies) = docked_terminal(cx);
    let (mut rows, ids) = custom([text("git status", true)]);
    for surface in Surface::ALL {
        let entry = Entry::Builtin(0);
        apply(&mut rows, Edit::Remove { surface, entry });
        let entry = Entry::Custom(ids[0]);
        let (zone, index) = (Zone::Keys, 0);
        apply(
            &mut rows,
            Edit::Insert {
                surface,
                entry,
                zone,
                index,
            },
        );
    }
    for layout in [bar::Layout::Row, bar::Layout::Bar] {
        let model = bar::model(&rows, Some(layout), Modifiers::default());
        let Some(bar::Item::Key(first)) = model.items().next() else {
            panic!("no first key in {layout:?}");
        };
        assert_eq!((first.id, &*first.label), (ids[0], "key"), "{layout:?}");
        // Snippets can be private: no identifier has the text.
        assert_eq!(first.name, format!("custom-{}", ids[0]));
    }
    install_rows(&view, cx, rows);
    cx.simulate_resize(gpui::size(px(340.), px(1032.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("key-band-custom-1000").is_some());
    assert!(cx.debug_bounds("key-band-ctrl").is_none());
}

#[test]
fn the_menu_ends_with_edit_keys_on_both_layouts() {
    for (layout, keys) in [(bar::Layout::Row, 6), (bar::Layout::Bar, 14)] {
        let model = bar::model(&KeyRows::default(), Some(layout), Modifiers::default());
        assert_eq!(model.menu_keys(), keys, "{layout:?}");
        let entries = model.menu_entries();
        assert_eq!(entries.len(), keys + 1, "{layout:?}");
        let last = entries.last().map(|entry| (entry.id, entry.title.as_str()));
        assert_eq!(last, Some((EDIT_ID, "Edit keys…")), "{layout:?}");
    }
}

/// The software keyboard's Return and Delete arrive as key presses
/// (herdr-uikit `insert_control`), not as text. A latched Shift must reach
/// them: ⇧ and Return is a new line in an agent's prompt, Return alone sends
/// the prompt.
#[gpui::test]
fn a_latch_reaches_the_software_keyboards_return_and_delete(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    for (latch, key, code, modifiers) in [
        ("shift", "enter", ClientKeyCode::Enter, SHIFT),
        ("alt", "enter", ClientKeyCode::Enter, ALT),
        ("alt", "backspace", ClientKeyCode::Backspace, ALT),
    ] {
        press_row_key(&view, cx, latch);
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert_eq!(
            received(&replies),
            down(code.clone(), modifiers),
            "{latch} {key}"
        );
        assert_eq!(selected(&view, cx), Vec::<&str>::new(), "{latch} {key}");
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert_eq!(received(&replies), down(code, 0), "{key} without a latch");
    }
}

/// A person can move the latches into the ⋯ menu, where a pressed one cannot
/// be seen. The ⋯ button shows then that the next key is not a plain one.
#[test]
fn a_latch_in_the_menu_is_drawn_on_its_button() {
    let mut rows = KeyRows::default();
    let control = catalog::id_of("ctrl").unwrap_or_else(|| panic!("no Control key"));
    let latch = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    for (surface, layout) in [
        (Surface::Row, bar::Layout::Row),
        (Surface::Bar, bar::Layout::Bar),
    ] {
        let more = |rows: &KeyRows, latch| bar::model(rows, Some(layout), latch).more_selected();
        assert!(!more(&rows, latch), "ctrl shows it itself on {layout:?}");
        apply(
            &mut rows,
            Edit::Move {
                surface,
                entry: Entry::Builtin(control),
                zone: Zone::Menu,
                index: 0,
            },
        );
        assert!(more(&rows, latch), "{layout:?}");
        assert!(!more(&rows, Modifiers::default()), "{layout:?}");
    }
}

/// Settings › Shortcuts › Control-J gives the keyboard's press to the input
/// method. A key of the key bar has no input method behind it: it is sent,
/// and the Return after it too.
#[gpui::test]
fn issue_1128_a_control_j_key_of_the_bar_is_still_sent(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (rows, ids) = custom([chord("ctrl+j")]);
    install_rows(&view, cx, rows);
    view.update(cx, |app, _| app.terminal.input.options.control_j_ime = true);
    press(&view, cx, ids[0]);
    cx.simulate_keystrokes("enter");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('j'), CTRL));
    assert_eq!(received(&replies), down(ClientKeyCode::Enter, 0));
}

/// The copy chord of a PC keyboard copies a selection from the key bar as it
/// does from the keyboard; without a selection it is the program's.
#[gpui::test]
fn issue_1502_a_copy_chord_of_the_bar_copies_the_selection(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    let (rows, ids) = custom([chord("ctrl+shift+c")]);
    install_rows(&view, cx, rows);
    let selected = view.update(cx, |app, cx| {
        app.select_shown(cx);
        let selection = app.handoff.selection.as_ref();
        selection.and_then(|selection| app.selection_text(selection, false))
    });
    let selected = selected.unwrap_or_else(|| panic!("nothing selected"));
    assert!(!selected.trim().is_empty(), "fixture: no text");
    press(&view, cx, ids[0]);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(selected));
    view.update(cx, |app, _| app.end_selection());
    press(&view, cx, ids[0]);
    assert_eq!(
        received(&replies),
        down(ClientKeyCode::Char('c'), CTRL | SHIFT)
    );
}

/// A host whose prefix is Control-J, given to the input method on the
/// keyboard: the bar's Prefix key is still the way to it.
#[gpui::test]
fn issue_1128_the_prefix_key_works_when_the_prefix_is_control_j(cx: &mut TestAppContext) {
    let (view, cx, replies) = docked_terminal(cx);
    view.update(cx, |app, _| {
        app.actions.herdr_prefix = true;
        app.terminal.input.options.control_j_ime = true;
        app.actions
            .host_keys
            .set_test_config(&app.terminal, "[keys]\nprefix = \"ctrl+j\"\n");
    });
    let armed = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.actions.host_keys.armed())
    };
    press_row_key(&view, cx, "prefix");
    assert!(armed(&view, cx), "the bar's Prefix key did nothing");
    // The prefix twice sends it once, as in Herdr.
    press_row_key(&view, cx, "prefix");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('j'), CTRL));
    assert!(!armed(&view, cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(received(&replies), down(ClientKeyCode::Enter, 0));
}
