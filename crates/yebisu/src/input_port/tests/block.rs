//! The block that `Effect::AskQuiet` asks for, from the app's side: what the
//! core is told in it, and what UIKit reads when it is told.
use super::{
    past::{open, searchable},
    support::{Desk, keys_down, keystroke, popup, terminal},
};
use crate::{
    input_port::{
        Surface,
        native::View,
        world::field::{FIND, HOST_NAME, RENAME},
    },
    shell::search::Dismissal,
};
use gpui::{EntityInputHandler as _, KeyDownEvent, KeyUpEvent, PlatformInput, TestAppContext};

/// `keys` of a keyboard go down and up before the block runs, behind a letter
/// that UIKit was given and has not typed yet: `text`. Then the block runs,
/// before the next frame.
fn behind_a_letter(desk: &mut Desk<'_>, text: &'static str, keys: &[&'static str]) {
    keys_down(&desk.view, desk.cx, 1);
    desk.press_for_uikit();
    desk.uikit_holds(text);
    desk.before_a_frame(|desk| {
        send_keys(desk, keys);
        desk.cx.run_until_parked();
    });
}

fn send_keys(desk: &mut Desk<'_>, keys: &[&'static str]) {
    let view = desk.view.clone();
    desk.cx.update(|window, cx| {
        let mut send = |keyed, event| {
            view.update(cx, |this, _| {
                this.input_port.view = Some(View {
                    responder: true,
                    keyed,
                    complete: true,
                });
            });
            window.dispatch_event(event, cx);
        };
        send(
            0,
            PlatformInput::KeyUp(KeyUpEvent {
                keystroke: keystroke("a"),
            }),
        );
        for key in keys {
            let keystroke = keystroke(key);
            let event = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            };
            send(1, PlatformInput::KeyDown(event));
            send(0, PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        }
    });
}

/// Whether the core heard what the last key that waited opened or closed
/// before the app asked it what to tell UIKit: in the record of its calls
/// `surfaces` stands between `quiet` and `tells`.
fn told_in_its_block(desk: &mut Desk<'_>) -> bool {
    let record = desk.update(|this, _, _| this.input_port.core.trace().record().to_string());
    let calls: Vec<&str> = record
        .split_whitespace()
        .map(|call| call.trim_start_matches(|char: char| char.is_ascii_digit()))
        .collect();
    let Some(moved) = calls.iter().rposition(|call| call.starts_with("surfaces:")) else {
        return false;
    };
    let before = calls[..moved].iter().rev();
    before
        .take_while(|call| !call.starts_with("tells"))
        .any(|call| call.starts_with("quiet"))
}

/// As `searchable`, and its host can rename.
fn desk_with_all(cx: &mut TestAppContext) -> Desk<'_> {
    let mut desk = searchable(cx);
    desk.both(|live| live.methods.push("workspace.rename".into()));
    desk
}

/// A key that closes something waits for a letter that UIKit still has. The
/// app says what closed in the same block: the letter behind it is the
/// terminal's, and UIKit reads the terminal's text before anything more is
/// typed.
#[gpui::test]
fn what_a_key_that_waited_closed_is_told_in_its_block(cx: &mut TestAppContext) {
    let mut desk = desk_with_all(cx);
    for (surface, key) in [
        (Surface::Find, "escape"),
        (Surface::Search, "escape"),
        (Surface::Search, "enter"),
        (Surface::Rename, "escape"),
        (Surface::Rename, "enter"),
        (Surface::Palette, "escape"),
        (Surface::Palette, "cmd-shift-p"),
        (Surface::Palette, "cmd-/"),
    ] {
        if surface == Surface::Rename {
            desk.update(|this, _, _| {
                this.run_rename_command(sheprd_commands::Command::RenameWorkspace)
                    .unwrap_or_else(|e| panic!("rename: {e}"));
            });
        } else {
            open(&mut desk, surface);
        }
        assert_eq!(desk.update(|this, _, _| this.top_surface()), Some(surface));
        let reads = desk.uikit_reads();
        behind_a_letter(&mut desk, "x", &[key, "k"]);
        let what = format!("{key} in {surface:?}");
        assert_eq!(desk.update(|this, _, _| this.top_surface()), None, "{what}");
        assert!(told_in_its_block(&mut desk), "{what}: told later");
        let reads = reads.take();
        assert_eq!(
            reads.get(1).map(String::as_str),
            Some(""),
            "{what}: {reads:?}"
        );
        assert_eq!(desk.received(), ["w1:p1:k"], "{what}");
        assert!(!desk.update(|this, _, _| this.typing_waits()), "{what}");
        desk.update(|this, _, _| this.clear_sidebar_filter());
    }
}

/// The same for keys that close what has no text, opened by a key that waited
/// before them.
#[gpui::test]
fn a_sheet_that_comes_and_goes_in_the_block_takes_no_letter(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    behind_a_letter(&mut desk, "x", &["cmd-,", "q", "escape", "k"]);
    assert_eq!(desk.update(|this, _, _| this.top_surface()), None);
    assert!(told_in_its_block(&mut desk), "told later");
    assert_eq!(desk.received(), ["x", "k"].map(|e| format!("w1:p1:{e}")));
}

/// Return in the palette runs a command that closes it and opens something
/// else. What is typed behind it goes there.
#[gpui::test]
fn what_a_return_that_waited_opened_is_told_in_its_block(cx: &mut TestAppContext) {
    let mut desk = desk_with_all(cx);
    for (query, last, surface, field) in [
        ("Rename Spac", "e", Surface::Rename, RENAME),
        ("Fin", "d", Surface::Find, FIND),
    ] {
        open(&mut desk, Surface::Palette);
        desk.insert(query);
        let reads = desk.uikit_reads();
        behind_a_letter(&mut desk, last, &["enter", "k"]);
        assert_eq!(desk.update(|this, _, _| this.top_surface()), Some(surface));
        assert!(told_in_its_block(&mut desk), "{query}: told later");
        // UIKit has the field's own text before the letter is typed into it.
        let name = desk.update(|this, _, _| this.rename_opens_with().to_owned());
        assert_eq!(name.is_empty(), surface == Surface::Find);
        let reads = reads.take();
        assert_eq!(reads.get(1), Some(&name), "{query}{last}: {reads:?}");
        let typed = desk.update(|this, _, _| this.field_text(field).map(str::to_owned));
        assert_eq!(typed.as_deref(), Some("k"), "{query}{last}");
        desk.press("escape");
        assert_eq!(desk.update(|this, _, _| this.top_surface()), None);
    }
    assert_eq!(desk.received(), [""; 0]);
}

/// UIKit works on its own copy of the text. Once the cursor is somewhere else
/// it is told, and reads the text that is there: it would convert, delete and
/// correct in the one that was left.
#[gpui::test]
fn uikit_reads_the_text_of_each_place_the_cursor_comes_to(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.set_sidebar_filter("shells"));
    let reads = desk.uikit_reads();
    let step = |desk: &mut Desk<'_>, what: &str, expected: &str| {
        let reads = reads.take();
        let last = reads.last().map(String::as_str);
        assert_eq!(last, Some(expected), "{what}: {reads:?}");
        desk.uikit_holds("");
    };
    desk.mark("か");
    desk.uikit_holds("か");
    open(&mut desk, Surface::Search);
    step(&mut desk, "from the terminal to a field", "shells");

    desk.mark("き");
    desk.uikit_holds("き");
    desk.update(|this, window, cx| this.close_search(Dismissal::Return, window, cx));
    step(&mut desk, "back to the terminal", "");

    for syllable in ["ㅎ", "하", "한"] {
        desk.korean(syllable != "ㅎ", syllable);
    }
    desk.both(|live| popup(live, Some("popup-1")));
    step(&mut desk, "to a popup, out of a Korean word", "");

    desk.mark("く");
    desk.uikit_holds("く");
    desk.both(|live| popup(live, None));
    step(&mut desk, "out of a popup that is gone", "");

    open(&mut desk, Surface::AddHost);
    desk.update(|this, _, cx| {
        this.set_host_text("me@box", cx);
        this.set_field_text(HOST_NAME, "mini", cx);
    });
    desk.cx.run_until_parked();
    reads.take();
    desk.mark("け");
    desk.uikit_holds("け");
    desk.update(|this, window, cx| this.focus_field(HOST_NAME, window, cx));
    step(&mut desk, "from field to field", "mini");

    desk.mark("こ");
    desk.update(|this, _, cx| this.set_field_text(HOST_NAME, "maxi", cx));
    step(&mut desk, "to a text that the app put there", "maxi");
}

/// To be told ends a composition (F9), so UIKit is left alone while the cursor
/// stays: with every frame, and with each answer of the host.
#[gpui::test]
fn uikit_is_not_told_while_a_composition_goes_on(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let reads = desk.uikit_reads();
    for text in ["ㄅ", "か", "かn", "かな"] {
        desk.mark(text);
        desk.frames();
        desk.both(|live| {
            if let Some(snapshot) = live.snapshot.as_mut() {
                std::sync::Arc::make_mut(snapshot).agents.clear();
            }
        });
    }
    assert_eq!(*reads.borrow(), [""; 0]);
    desk.insert("仮名");
    assert_eq!(desk.received(), ["w1:p1:仮名"]);
    // Nor as it deletes a Korean word, and the program what it has of that:
    // the block only sends those keys.
    for (again, syllable) in [(false, "하"), (true, "한"), (false, "그")] {
        desk.korean(again, syllable);
    }
    reads.take();
    for last in [1..2, 0..1] {
        desk.update(|this, window, cx| {
            this.set_selected_text_range(last.clone(), window, cx);
            this.replace_text_in_range(Some(last), "", window, cx);
        });
    }
    assert_eq!(
        desk.received(),
        ["한", "Backspace"].map(|e| format!("w1:p1:{e}"))
    );
    assert_eq!(*reads.borrow(), [""; 0]);
}
