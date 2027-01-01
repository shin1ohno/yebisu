//! P8 steps 3, 4 and 6 and the SH1-153 step about a cancelled image paste
//! (docs/device-check.md), on both kinds of Herdr where the step names none:
//! what one paste is on the wire, which half of a copied item it takes, what
//! a second paste says while the first is prepared, and what the Edit menu
//! offers after a selection gave a paste up.
use crate::{
    edit_menu::{Availability, EditAction, MenuPresenter, MenuToken},
    handoff_switch_tests::rig::{NEW, OLD, Rig, image, path, png},
};
use gpui::{
    AnyWindowHandle, ClipboardEntry, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    Pixels, Point, TestAppContext, point, px,
};
use std::{cell::RefCell, rc::Rc};

const PASTE: &str = "shell-overflow-item-Paste";
const PASTE_IMAGE: &str = "shell-overflow-item-Paste image";

fn first(core: bool) -> &'static str {
    if core { "t1" } else { "w1:p1" }
}

/// A window with one connected host, ready for a paste.
fn terminal<'a>(cx: &'a mut TestAppContext, core: bool) -> Rig<'a> {
    let mut rig = Rig::new(cx, core, &["a"]);
    rig.row = format!("Herdr {}", if core { 2 } else { 1 });
    rig.shows("a", first(core));
    rig
}

fn native_paste(rig: &mut Rig) {
    rig.view.update_in(rig.cx, |this, window, cx| {
        this.native_menu_action(EditAction::Paste, None, window, cx);
    });
}

/// A key as the window gets it from a hardware keyboard, down and up.
fn press(rig: &mut Rig, key: &str, modifiers: Modifiers) {
    let keystroke = Keystroke {
        key: key.into(),
        key_char: None,
        modifiers,
    };
    rig.cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    rig.cx.simulate_event(KeyUpEvent { keystroke });
}

/// Types `word` and returns what arrived up to it, from `before` on.
fn arrived(rig: &mut Rig, before: usize, word: &str) -> Vec<String> {
    let terminal = first(rig.core);
    rig.shows("a", terminal);
    rig.commit(word);
    rig.arrives(0, &format!("{terminal} text {word}"));
    rig.connections[0].received().split_off(before)
}

/// dc-log-p8/p8-3.4, 4.2 and 4.3.
#[gpui::test]
fn one_paste_is_one_event_with_the_right_content(cx: &mut TestAppContext) {
    const LINES: &str = "one\n\ttwo\n\n三行目\n";
    for core in [false, true] {
        let mut rig = terminal(cx, core);
        let terminal = first(core);
        for command_v in [false, true] {
            let what = format!("dc-log-p8/p8-3.4 {}, Command-V {command_v}", rig.row);
            let before = rig.connections[0].received().len();
            rig.copy_text(LINES);
            if command_v {
                press(&mut rig, "v", Modifiers::command());
            } else {
                native_paste(&mut rig);
            }
            rig.worker_ends();
            let word = format!("end-{command_v}");
            assert_eq!(
                arrived(&mut rig, before, &word),
                [
                    format!("{terminal} paste {LINES}"),
                    format!("{terminal} text {word}")
                ],
                "{what}"
            );
        }
        let shadow = || ClipboardEntry::String("shadow".to_owned().into());
        for (order, entries) in [[shadow(), image(png(NEW))], [image(png(NEW)), shadow()]]
            .into_iter()
            .enumerate()
        {
            let before = rig.connections[0].received().len();
            rig.copy(entries.into());
            rig.menu(PASTE_IMAGE);
            rig.worker_ends();
            let word = format!("image-{order}");
            let mut expected = vec![format!("{terminal} picture Ok(Png) {}x{}", NEW.0, NEW.1)];
            expected.extend(core.then(|| format!("{terminal} paste {}", path(order))));
            expected.push(format!("{terminal} text {word}"));
            let got = arrived(&mut rig, before, &word);
            assert_eq!(got, expected, "dc-log-p8/p8-4.3 {} {order}", rig.row);

            let before = before + got.len();
            rig.menu(PASTE);
            rig.worker_ends();
            let word = format!("text-{order}");
            assert_eq!(
                arrived(&mut rig, before, &word),
                [
                    format!("{terminal} paste shadow"),
                    format!("{terminal} text {word}")
                ],
                "dc-log-p8/p8-4.2 {} {order}",
                rig.row
            );
        }
    }
}

/// dc-log-p8/p8-6.10: the status line says so by itself after each further
/// paste and keeps saying it over the host's output, the clipboard is not read
/// again and only the first paste arrives.
#[gpui::test]
fn a_second_paste_during_the_preparation_reports_busy(cx: &mut TestAppContext) {
    const BUSY: &str = "Paste refused: preparation busy or frame pending";
    for core in [false, true] {
        let mut rig = terminal(cx, core);
        let reads = |rig: &mut Rig| {
            rig.view
                .read_with(rig.cx, |this, _| this.handoff.clipboard_reads)
        };
        let gate = rig.hold_preparation();
        rig.copy(vec![image(png(NEW))]);
        rig.menu(PASTE_IMAGE);
        assert!(gate.entered(), "dc-log-p8/p8-6.10 {}", rig.row);
        assert_ne!(rig.said(BUSY), Ok(()), "dc-log-p8/p8-6.10 {}", rig.row);
        for (item, entry) in [
            (PASTE, ClipboardEntry::String("second".to_owned().into())),
            (PASTE_IMAGE, image(png(OLD))),
        ] {
            rig.view
                .update(rig.cx, |this, _| this.terminal.end_reason());
            rig.copy(vec![entry]);
            rig.menu(item);
            let what = format!("dc-log-p8/p8-6.10 {} {item}", rig.row);
            assert_eq!(rig.said(BUSY), Ok(()), "{what}");
            rig.host_speaks();
            assert_eq!(rig.said(BUSY), Ok(()), "{what}: after the host's output");
            assert_eq!(reads(&mut rig), 1, "{what}: read again");
        }
        gate.release();
        rig.worker_ends();
        // The first paste is through; why there is no second one still stands.
        let what = format!("dc-log-p8/p8-6.10 {}", rig.row);
        assert_eq!(rig.said(BUSY), Ok(()), "{what}: after the first paste");
        let terminal = first(core);
        let mut expected = vec![format!("{terminal} picture Ok(Png) {}x{}", NEW.0, NEW.1)];
        expected.extend(core.then(|| format!("{terminal} paste {}", path(0))));
        expected.push(format!("{terminal} text after"));
        assert_eq!(
            arrived(&mut rig, 0, "after"),
            expected,
            "dc-log-p8/p8-6.10 {}",
            rig.row
        );
        // Typing was the next act.
        assert_ne!(rig.said(BUSY), Ok(()), "{what}: after typing");
    }
}

/// The policies yebisu gave UIKit for its Edit menu, the last one in force.
struct Published(Rc<RefCell<Vec<Option<Availability>>>>);
impl MenuPresenter for Published {
    fn publish(&mut self, _: AnyWindowHandle, availability: Option<Availability>) {
        self.0.borrow_mut().push(availability);
    }
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        None
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

/// dc-menu-inactive/153-5.1 to 5.3, for Herdr 1 as the step says.
#[gpui::test]
fn cancelled_image_paste_frees_the_menu_and_never_arrives(cx: &mut TestAppContext) {
    let mut rig = terminal(cx, false);
    let published = Rc::new(RefCell::new(Vec::new()));
    rig.view.update(rig.cx, |this, _| {
        this.edit_menu.presenter = Box::new(Published(published.clone()));
        this.smoke_mode = false;
    });
    let paste = || {
        published
            .borrow()
            .last()
            .map(|a| a.is_some_and(|a| a.paste))
    };
    let quiet = |rig: &mut Rig| {
        rig.view.read_with(rig.cx, |this, _| {
            assert!(this.terminal.link.take_update().is_none(), "host output");
        });
    };
    let cell = |rig: &mut Rig, column: f32| {
        let g = rig.view.read_with(rig.cx, |this, _| this.terminal.geometry);
        g.grid.origin + point(px((column + 0.5) * g.cell_width), px(7.5 * g.cell_height))
    };
    // Row 7 of the host's frame is "ANSI palette and truecolour".
    let (from, to) = (cell(&mut rig, 1.), cell(&mut rig, 4.));

    let gate = rig.hold_preparation();
    rig.copy(vec![image(png(OLD))]);
    native_paste(&mut rig);
    rig.commit("x");
    press(&mut rig, "a", Modifiers::control());
    let serial = rig.serial();
    let held = rig
        .view
        .read_with(rig.cx, |this, _| this.handoff.held.len());
    assert!(held >= 2, "dc-menu-inactive/153-5.3: {held} keys wait");
    assert!(gate.entered(), "the picture is prepared");

    let none = Modifiers::none();
    rig.cx.simulate_mouse_down(from, MouseButton::Left, none);
    rig.cx.simulate_mouse_move(to, MouseButton::Left, none);
    rig.cx.simulate_mouse_up(to, MouseButton::Left, none);
    rig.cx.run_until_parked();
    let selected = rig.view.read_with(rig.cx, |this, _| {
        this.handoff.selection.as_ref().and_then(|s| s.text())
    });
    assert_eq!(selected.as_deref(), Some("ANSI"), "a selection of cells");
    assert_ne!(
        rig.serial(),
        serial,
        "dc-menu-inactive/153-5.2: not given up"
    );
    assert_eq!(
        paste(),
        Some(false),
        "dc-menu-inactive/153-5.1: Paste is off while the worker goes on"
    );
    quiet(&mut rig);

    gate.release();
    rig.cx.run_until_parked();
    assert_eq!(
        paste(),
        Some(true),
        "dc-menu-inactive/153-5.1: Paste is on again without a key or output"
    );
    quiet(&mut rig);

    rig.cx.simulate_click(from, none);
    assert_eq!(
        arrived(&mut rig, 0, "after"),
        ["w1:p1 text after"],
        "dc-menu-inactive/153-5.2 and 5.3: after the focus came back"
    );
    // Keys that were kept would leave behind the next paste.
    rig.cx.simulate_click(from, none);
    rig.copy_text("fresh");
    native_paste(&mut rig);
    rig.worker_ends();
    assert_eq!(
        arrived(&mut rig, 1, "end"),
        ["w1:p1 paste fresh", "w1:p1 text end"],
        "dc-menu-inactive/153-5.2 and 5.3: behind the next paste"
    );
}
