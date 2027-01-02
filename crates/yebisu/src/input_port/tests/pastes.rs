//! A paste has its place among the keys, on the way to the wire as well.
use super::{
    past::{close, open},
    support::{Desk, herdr_2, popup, terminal, texts, typed_until_ctrl_e},
};
use crate::{
    edit_menu::EditAction,
    handoff::AsyncPublicationGate,
    input_port::{Surface, world::field},
    input_target::Until,
    live::Live,
    shell::key_band::Action,
};
use gpui::{ClipboardItem, TestAppContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn copy(desk: &mut Desk<'_>, text: &str) {
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string(text.into()));
}

/// While the connection writes a large paste its queue fills up, and what is
/// typed on waits outside of it. A second paste did not wait there: it found
/// the queue full and was dropped, or overtook the letters.
#[gpui::test]
fn a_paste_waits_with_the_keys_for_a_busy_connection(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let (gate, control) = AsyncPublicationGate::new();
    desk.update(|this, _, _| this.input_port.pastes.publication_gate = Some(gate));
    copy(&mut desk, "FIRST");
    desk.press("cmd-v");
    for _ in 0..100 {
        desk.press("x");
    }
    copy(&mut desk, "SECOND");
    desk.press("cmd-v");
    desk.press("enter");
    control.release();
    desk.until("the end of both", |this| {
        this.input_port.pastes.running == 0 && !this.terminal.link.holds_paste(2)
    });
    let received = desk.received();
    let keys = received.iter().filter(|event| *event == "w1:p1:x").count();
    assert_eq!(keys, 100);
    assert_eq!(received[0], "w1:p1:[FIRST]");
    assert_eq!(received[101..], ["w1:p1:[SECOND]", "w1:p1:Enter"]);
    assert_eq!(desk.notice(), None);
}

/// Two switches are over at once. The refusal of what was typed for the one
/// threw away the paste for the other, which was behind it in the same batch.
#[gpui::test]
fn a_refusal_leaves_the_paste_behind_it_alone(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let ask = |desk: &mut Desk<'_>, serial| {
        desk.update(|this, _, cx| {
            let until = Until::Command(serial);
            this.terminal.switch.ask(until, Instant::now());
            this.sync_input(None, cx);
        });
    };
    ask(&mut desk, 1);
    desk.press("l");
    ask(&mut desk, 2);
    copy(&mut desk, "KEPT");
    desk.press("cmd-v");
    desk.both(|live| {
        live.core.answered = 2;
        live.core.led = Arc::new(vec![(2, "w1:p1".into())]);
    });
    desk.update(|this, _, cx| {
        this.poll_input_transport(Instant::now(), cx);
        this.sync_input(None, cx);
    });
    assert!(desk.notice().is_some(), "the letter had no terminal");
    desk.until("the paste", |this| this.input_port.pastes.running == 0);
    assert_eq!(desk.received(), ["w1:p1:[KEPT]"]);
}

/// Paste in the key row or a menu with no terminal to take it: the same
/// notice as for a key.
#[gpui::test]
fn a_paste_without_a_terminal_is_refused_aloud(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    copy(&mut desk, "NOWHERE");
    desk.update(|this, _, _| this.terminal.reconnect.suspended = true);
    desk.frames();
    desk.update(|this, _, cx| this.start_paste(false, cx));
    assert!(desk.notice().is_some(), "refused in silence");
}

/// Herdr 2 takes an image in two steps, and what is typed behind it waits for
/// the second. An image that cannot be read has neither: the person is told,
/// and the rest goes out.
#[gpui::test]
fn a_broken_image_holds_nothing_back_on_herdr_2(cx: &mut TestAppContext) {
    let (mut desk, _host, wire) = herdr_2(cx);
    let broken = gpui::Image::from_bytes(gpui::ImageFormat::Png, b"no image".to_vec());
    desk.cx
        .write_to_clipboard(ClipboardItem::new_image(&broken));
    let gate = desk.cx.executor().timer(Duration::from_millis(500));
    desk.update(|this, _, cx| {
        this.input_port.pastes.completion_gate = Some(gate);
        this.start_paste(false, cx);
    });
    desk.press("k");
    assert!(desk.update(|this, _, _| this.typing_waits()), "overtaken");
    desk.cx.executor().advance_clock(Duration::from_millis(500));
    desk.until("the end of the paste", |this| {
        this.input_port.pastes.running == 0
    });
    assert!(desk.notice().is_some(), "nobody was told");
    assert!(!desk.update(|this, _, _| this.typing_waits()), "k waits on");
    desk.press("ctrl-e");
    assert_eq!(typed_until_ctrl_e(&wire), "k");
}

/// Each paste on its way holds its content, 2 MiB at most, so there are four at
/// once. The person is told of the next one, and can paste again once they
/// went out.
#[gpui::test]
fn a_fifth_paste_at_once_is_refused_aloud(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let paste = |desk: &mut Desk<'_>, text: &str| {
        let (gate, control) = AsyncPublicationGate::new();
        desk.update(|this, _, _| this.input_port.pastes.publication_gate = Some(gate));
        copy(desk, text);
        desk.press("cmd-v");
        control
    };
    let mut held = Vec::new();
    for text in ["1", "2", "3", "4"] {
        held.push(paste(&mut desk, text));
        assert_eq!(desk.notice(), None, "{text} was refused");
    }
    drop(paste(&mut desk, "5"));
    let told = desk.notice();
    assert!(
        told.as_deref().is_some_and(|told| told.contains("Paste")),
        "{told:?}"
    );
    desk.press("k");
    for control in held {
        control.release();
    }
    desk.until("the end of all", |this| this.input_port.pastes.running == 0);
    paste(&mut desk, "6").release();
    desk.until("the next one", |this| this.input_port.pastes.running == 0);
    assert_eq!(
        desk.received(),
        ["[1]", "[2]", "[3]", "[4]", "k", "[6]"].map(|e| format!("w1:p1:{e}"))
    );
    assert_eq!(desk.notice(), None);
}

/// The host closes this pane, and the one beside it has the cursor.
fn without_pane(live: &mut Live, pane: &str) {
    if let Some(snapshot) = live.snapshot.as_mut() {
        let snapshot = Arc::make_mut(snapshot);
        snapshot.panes.retain(|of| of.pane_id != pane);
        snapshot.focused_pane_id = Some("w1:p3".into());
    }
}

/// A large paste is encoded by a worker, and its terminal can be gone as that
/// ends. Nothing of it is sent to anyone, the person is told, and what is
/// typed then goes out. A terminal that is only no longer shown gets it.
#[gpui::test]
fn a_paste_being_encoded_goes_to_its_own_terminal_or_nowhere(cx: &mut TestAppContext) {
    type Change = fn(&mut Live);
    let changes: [(&str, Change, Change, &str, bool); 4] = [
        (
            "the pane ends",
            |_| {},
            |live| without_pane(live, "w1:p1"),
            "w1:p3",
            false,
        ),
        (
            "the popup closes",
            |live| popup(live, Some("popup-1")),
            |live| popup(live, None),
            "w1:p1",
            false,
        ),
        (
            "the host starts again",
            |_| {},
            |live| {
                if let Some(snapshot) = live.snapshot.as_mut() {
                    Arc::make_mut(snapshot).boot_id = "boot-v2".into();
                }
            },
            "w1:p1",
            false,
        ),
        (
            "another pane is shown",
            |_| {},
            |live| {
                if let Some(snapshot) = live.snapshot.as_mut() {
                    Arc::make_mut(snapshot).focused_pane_id = Some("w1:p3".into());
                }
            },
            "w1:p3",
            true,
        ),
    ];
    for (what, before, change, next, arrives) in changes {
        let mut desk = terminal(cx);
        desk.both(before);
        let (gate, control) = AsyncPublicationGate::new();
        desk.update(|this, _, _| this.input_port.pastes.publication_gate = Some(gate));
        copy(&mut desk, "LARGE");
        desk.press("cmd-v");
        assert_eq!(desk.update(|this, _, _| this.input_port.pastes.running), 1);
        desk.both(change);
        control.release();
        desk.until("the end of it", |this| this.input_port.pastes.running == 0);
        let told = desk.notice();
        assert_eq!(told.is_none(), arrives, "{what}: {told:?}");
        desk.press("k");
        let mut expected = vec![format!("{next}:k")];
        if arrives {
            expected.insert(0, "w1:p1:[LARGE]".into());
        }
        if what == "the host starts again" {
            // This peer has one boot, and refuses the other.
            let got = texts(&desk.wire);
            assert!(!got.contains(&"[LARGE]".into()), "{what}: {got:?}");
        } else {
            assert_eq!(desk.received(), expected, "{what}");
        }
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// An image is made smaller before it is encoded, which takes longer. The pane
/// it is for ends in the first step or in the second.
#[gpui::test]
fn an_image_whose_pane_ends_is_told_of_and_not_sent(cx: &mut TestAppContext) {
    for ends in ["never", "made smaller", "encoded"] {
        let mut desk = terminal(cx);
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(4, 4)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap_or_else(|e| panic!("png: {e}"));
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.into_inner());
        desk.cx.write_to_clipboard(ClipboardItem::new_image(&image));
        let step = Duration::from_millis(500);
        let smaller = desk.cx.executor().timer(step);
        let (gate, control) = AsyncPublicationGate::new();
        desk.update(|this, _, _| {
            this.input_port.pastes.completion_gate = Some(smaller);
            this.input_port.pastes.publication_gate = Some(gate);
        });
        desk.press("cmd-v");
        if ends == "made smaller" {
            desk.both(|live| without_pane(live, "w1:p1"));
        }
        desk.cx.executor().advance_clock(step);
        desk.cx.run_until_parked();
        if ends == "encoded" {
            desk.both(|live| without_pane(live, "w1:p1"));
        }
        control.release();
        desk.until("the end of it", |this| this.input_port.pastes.running == 0);
        let told = desk.notice();
        assert_eq!(told.is_none(), ends == "never", "{ends}: {told:?}");
        desk.press("k");
        let expected: &[_] = match ends {
            "never" => &["w1:p1:image", "w1:p1:k"],
            _ => &["w1:p3:k"],
        };
        assert_eq!(desk.received(), expected, "{ends}");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// The connection is replaced while the paste is encoded. The new one gets
/// nothing of it, and is not held up by it.
#[gpui::test]
fn a_paste_being_encoded_does_not_reach_the_next_connection(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let (gate, control) = AsyncPublicationGate::new();
    desk.update(|this, _, _| this.input_port.pastes.publication_gate = Some(gate));
    copy(&mut desk, "LARGE");
    desk.press("cmd-v");
    let (client, left) = desk.next_peer_keeping_the_old();
    desk.install(client);
    desk.fit();
    desk.wait_for_sizes(1, 2);
    control.release();
    desk.until("the end of it", |this| this.input_port.pastes.running == 0);
    assert!(desk.notice().is_some(), "nobody was told");
    assert_eq!(texts(&left), [""; 0]);
    desk.press("k");
    assert_eq!(desk.received(), ["w1:p1:k"]);
}

/// Each way to ask for a paste without a key: UIKit's menu, which sends the key
/// it stands for, and a button of the app (the key row, the edit bar, a menu
/// of a pane). Where a field has the cursor it is the field's.
#[gpui::test]
fn a_paste_by_menu_goes_into_the_field_with_the_cursor(cx: &mut TestAppContext) {
    type Paste = fn(&mut Desk<'_>);
    let ways: [(&str, Paste); 3] = [
        ("UIKit's menu", |desk| {
            desk.update(|this, _, _| this.input_port.command = Some(EditAction::Paste));
            desk.press("cmd-v");
            desk.update(|this, _, _| this.input_port.command = None);
        }),
        ("the key row", |desk| {
            desk.update(|this, window, cx| this.press_key_band(Action::Paste, window, cx));
        }),
        ("a menu of the app", |desk| {
            desk.update(|this, _, cx| this.start_paste(false, cx));
        }),
    ];
    let mut words = ["か", "き", "く", "け", "こ", "さ", "し", "す", "せ"].into_iter();
    let mut desk = terminal(cx);
    copy(&mut desk, "2222\n");
    for (way, paste) in ways {
        for (surface, id) in [
            (Surface::AddHost, field::HOST),
            (Surface::Search, field::SEARCH),
            (Surface::Palette, field::PALETTE),
            (Surface::Forward, field::PORT),
        ] {
            open(&mut desk, surface);
            let what = format!("{way} in {surface:?}");
            let text = |desk: &mut Desk<'_>| {
                desk.update(|this, _, _| this.field_text(id).map(str::to_owned))
            };
            paste(&mut desk);
            assert_eq!(text(&mut desk).as_deref(), Some("2222"), "{what}");
            // Over what is selected.
            desk.press("cmd-a");
            paste(&mut desk);
            assert_eq!(text(&mut desk).as_deref(), Some("2222"), "{what}, selected");
            if surface != Surface::Forward {
                // Behind a word that is being composed, which ends with it.
                // Each is another one: UIKit marks the last again (F78).
                let word = words.next().unwrap_or_else(|| panic!("no word left"));
                desk.mark(word);
                desk.uikit_holds(word);
                paste(&mut desk);
                desk.insert("x");
                let expected = format!("2222{word}2222x");
                assert_eq!(text(&mut desk), Some(expected), "{what}");
            }
            assert_eq!(desk.notice(), None, "{what}");
            close(&mut desk, surface);
        }
    }
    assert_eq!(desk.received(), [""; 0]);
    assert_eq!(
        desk.update(|this, _, _| this.input_port.pastes.clipboard_reads),
        0,
        "the terminal's paste"
    );
}

/// A letter right behind it, before a frame, comes after the pasted text.
#[gpui::test]
fn a_letter_stays_behind_a_paste_by_menu(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let mut desk = terminal(cx);
    copy(&mut desk, "22");
    open(&mut desk, Surface::Search);
    desk.before_a_frame(|desk| {
        let typed = |desk: &mut Desk<'_>| {
            desk.update(|this, _, _| this.field_text(field::SEARCH).map(str::to_owned))
        };
        // A menu of the app has no window at hand.
        let view = desk.view.clone();
        desk.cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.start_paste(false, cx);
                this.replace_text_in_range(None, "x", window, cx);
            });
        });
        assert_eq!(typed(desk).as_deref(), Some("22x"));
        // With nothing behind it, it is there without waiting for a frame.
        view.update(desk.cx, |this, cx| this.start_paste(false, cx));
        desk.cx.run_until_parked();
        assert_eq!(typed(desk).as_deref(), Some("22x22"));
    });
    assert_eq!(desk.received(), [""; 0]);
}

/// A field that a job reads takes no paste, and says so.
#[gpui::test]
fn a_paste_by_menu_into_a_field_that_waits_is_refused_aloud(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    copy(&mut desk, "late");
    open(&mut desk, Surface::AddHost);
    desk.insert("me@box");
    desk.update(|this, _, cx| {
        this.setup.busy = true;
        cx.notify();
    });
    desk.update(|this, _, cx| this.start_paste(false, cx));
    assert!(desk.notice().is_some(), "refused in silence");
    desk.update(|this, _, _| this.setup.busy = false);
    assert_eq!(
        desk.update(|this, _, _| this.host_text().to_owned()),
        "me@box"
    );
    assert_eq!(desk.received(), [""; 0]);
}
