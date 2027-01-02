//! An answer that was under way before the question could be read is none. A host
//! sees the keys and fingers, and chooses when it asks.
use super::{
    stage::{NO_MODS, Stage, app, at},
    support::Outcome,
};
use crate::question::CALM;
use gpui::{
    ClipboardItem, KeyDownEvent, Keystroke, Modifiers, MouseButton, Pixels, Point, TouchPhase,
};
use std::time::Duration;
use yebisu_scene_wire::{Button, ClientControl, HostControl};

const SECRET: &str = "one-time code 123456";
/// As long as no repeat of a held key or double tap lasts.
const SHORT: Duration = Duration::from_millis(50);

fn stage(app: &mut gpui::TestAppContext) -> Outcome<Stage<'_>> {
    let stage = Stage::new(app)?;
    let secret = ClipboardItem::new_string(SECRET.to_owned());
    stage.cx.write_to_clipboard(secret);
    Ok(stage)
}

fn key(stage: &mut Stage, key: &str, is_held: bool) {
    stage.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            key: key.to_owned(),
            key_char: (key == "enter").then(|| "\n".to_owned()),
            modifiers: Modifiers::default(),
        },
        is_held,
        prefer_character_input: false,
    });
}

/// Asks for the clipboard and waits until the surface knows.
fn ask(stage: &mut Stage, id: u32) -> Outcome {
    stage.host.say(&HostControl::ClipboardRead { id })?;
    stage.until("the question", |this| this.notice.asks())
}

fn is_up(stage: &mut Stage) -> bool {
    stage.cx.debug_bounds("remote-question").is_some()
}

fn yes(stage: &mut Stage) -> Outcome<Point<Pixels>> {
    let button = stage.cx.debug_bounds("remote-answer-yes");
    Ok(button.ok_or("no button")?.center())
}

fn allowed(id: u32) -> ClientControl {
    let text = Some(SECRET.to_owned());
    ClientControl::Clipboard { id, text }
}

fn refused(id: u32) -> ClientControl {
    ClientControl::Clipboard { id, text: None }
}

/// A line is typed into a terminal, and its Return comes right after the card.
#[test]
fn no_key_says_yes_and_a_hasty_one_says_nothing() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    key(&mut stage, "enter", false);
    assert!(matches!(stage.said()?, ClientControl::KeyDown { .. }));
    ask(&mut stage, 7)?;
    // It was down when the card came up, so the host hears it let go.
    assert!(matches!(stage.said()?, ClientControl::KeyUp { .. }));
    for is_held in [true, false, true] {
        key(&mut stage, "enter", is_held);
        key(&mut stage, "escape", is_held);
    }
    stage.wait(CALM - SHORT);
    key(&mut stage, "enter", false);
    stage.silence()?;
    stage.wait(CALM);
    // The repeats of a key that is still down go on for as long as it is.
    key(&mut stage, "enter", true);
    key(&mut stage, "space", false);
    key(&mut stage, "y", false);
    assert!(is_up(&mut stage));
    stage.silence()?;
    for (id, name) in [(7, "enter"), (8, "escape")] {
        if id > 7 {
            ask(&mut stage, id)?;
            stage.wait(CALM);
        }
        key(&mut stage, name, false);
        assert_eq!(stage.said()?, refused(id), "{name} is the safe answer");
    }
    assert!(!is_up(&mut stage));
    stage.silence()
}

/// The host learned where the button comes up, and asks while a finger is there.
#[test]
fn a_finger_that_is_down_keeps_the_question_away() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    ask(&mut stage, 1)?;
    let there = yes(&mut stage)?;
    stage.wait(CALM);
    key(&mut stage, "escape", false);
    assert_eq!(stage.said()?, refused(1));

    stage.touch(TouchPhase::Started, there);
    ask(&mut stage, 2)?;
    stage.wait(CALM * 2);
    assert!(!is_up(&mut stage), "not under a finger");
    // The finger means what was there when it came: here it rested.
    stage.touch(TouchPhase::Ended, there);
    assert!(matches!(stage.said()?, ClientControl::LongPress { .. }));
    assert!(is_up(&mut stage));
    stage.silence()?;
    // The second tap of a double tap.
    stage.touch(TouchPhase::Started, there);
    stage.touch(TouchPhase::Ended, there);
    // And one that begins too early and ends late.
    stage.wait(CALM - SHORT);
    stage.touch(TouchPhase::Started, there);
    stage.wait(SHORT * 2);
    stage.touch(TouchPhase::Ended, there);
    assert!(is_up(&mut stage));
    stage.silence()?;
    // Somebody who goes on tapping has not looked up.
    for _ in 0..20 {
        stage.wait(SHORT * 3);
        stage.touch(TouchPhase::Started, there);
        stage.touch(TouchPhase::Ended, there);
    }
    assert!(is_up(&mut stage));
    stage.silence()?;
    // Somebody who has read it.
    stage.wait(CALM);
    stage.touch(TouchPhase::Started, there);
    stage.touch(TouchPhase::Ended, there);
    assert_eq!(stage.said()?, allowed(2));
    assert!(!is_up(&mut stage));
    stage.silence()
}

/// The same for a finger that scrolls, one that drags, and a mouse.
#[test]
fn every_press_is_waited_for() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    let (from, to) = (at(300.0, 300.0), at(300.0, 200.0));
    stage.touch(TouchPhase::Started, from);
    stage.touch(TouchPhase::Moved, to);
    ask(&mut stage, 1)?;
    assert!(!is_up(&mut stage));
    stage.touch(TouchPhase::Cancelled, to);
    stage.cx.run_until_parked();
    assert!(is_up(&mut stage));
    stage.wait(CALM);
    key(&mut stage, "enter", false);
    while stage.said()? != refused(1) {}

    let (button, keys) = (MouseButton::Left, Modifiers::default());
    stage.cx.simulate_mouse_down(from, button, keys);
    ask(&mut stage, 2)?;
    stage.wait(CALM);
    assert!(!is_up(&mut stage));
    stage.cx.simulate_mouse_up(from, button, keys);
    stage.cx.run_until_parked();
    assert!(is_up(&mut stage));
    let press = ClientControl::Press {
        win: 1,
        x: 300.0,
        y: 300.0,
        button: Button::Left,
        clicks: 1,
        mods: NO_MODS,
    };
    assert_eq!(stage.said()?, press);
    assert!(matches!(stage.said()?, ClientControl::Release { .. }));
    let there = yes(&mut stage)?;
    stage.cx.simulate_click(there, keys);
    // One that begins too early is none, however long it lasts.
    stage.cx.simulate_mouse_down(there, button, keys);
    stage.wait(CALM);
    stage.wait(CALM);
    stage.cx.simulate_mouse_up(there, button, keys);
    stage.silence()?;
    stage.wait(CALM);
    stage.cx.simulate_click(there, keys);
    assert_eq!(stage.said()?, allowed(2));
    Ok(())
}

/// iPadOS can take a finger back without a word, as when its own screen comes
/// down. The question must not wait for ever then.
#[test]
fn a_finger_that_went_unheard_is_forgotten_on_the_return() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    stage.touch(TouchPhase::Started, at(300.0, 300.0));
    stage.touch(TouchPhase::Cancelled, at(300.0, 300.0));
    ask(&mut stage, 1)?;
    stage.act(|this, _, cx| this.let_go(cx));
    assert!(!is_up(&mut stage));
    stage.act(|this, _, cx| this.return_to_screen(cx));
    stage.cx.run_until_parked();
    assert!(is_up(&mut stage));
    Ok(())
}

/// Each question is read for itself, and again after something lay above it.
#[test]
fn the_time_starts_anew_for_every_question_and_after_a_sheet() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    for id in [1, 2] {
        stage.host.say(&HostControl::ClipboardRead { id })?;
    }
    stage.until("both", |this| this.notice.waiting() == 2)?;
    stage.wait(CALM);
    let there = yes(&mut stage)?;
    stage.cx.simulate_click(there, Modifiers::default());
    assert_eq!(stage.said()?, allowed(1));
    stage.cx.simulate_click(there, Modifiers::default());
    stage.silence()?;
    assert!(is_up(&mut stage), "the second one is still there");

    // A sheet of yebisu has the keys: the card is under it.
    stage.wait(CALM);
    let sheet = stage.cx.update(|_, cx| cx.focus_handle());
    stage.cx.update(|window, cx| sheet.focus(window, cx));
    // The sheet is drawn, and the surface below with it, more than once.
    for _ in 0..3 {
        stage.act(|_, _, cx| cx.notify());
        stage.wait(CALM);
    }
    stage.act(|this, window, cx| this.take_keys(window, cx));
    stage.cx.simulate_click(there, Modifiers::default());
    stage.silence()?;
    stage.wait(CALM);
    stage.cx.simulate_click(there, Modifiers::default());
    assert_eq!(stage.said()?, allowed(2));
    Ok(())
}

/// A link goes to the site that the card names, and to nothing longer.
#[test]
fn the_card_names_the_site_of_a_link() -> Outcome {
    let mut app = app();
    let mut stage = stage(&mut app)?;
    let filler = "a".repeat(420);
    let url = format!("https://accounts.example&session={filler}@evil.example/login");
    stage.host.say(&HostControl::OpenUrl { url })?;
    let url = format!("https://accounts.example.evil.example/{filler}");
    stage.host.say(&HostControl::OpenUrl { url: url.clone() })?;
    stage.until("the question", |this| this.notice.asks())?;
    assert_eq!(
        stage.read(|this| this.notice.waiting()),
        1,
        "the first is refused"
    );
    let card = stage.cx.debug_bounds("remote-question").ok_or("no card")?;
    for name in ["remote-question-site", "remote-question-address"] {
        let lines = stage.cx.debug_bounds(name).ok_or(name)?;
        assert!(
            card.contains(&lines.origin) && card.contains(&lines.bottom_right()),
            "{name}"
        );
    }
    stage.wait(CALM);
    let there = yes(&mut stage)?;
    stage.cx.simulate_click(there, Modifiers::default());
    assert_eq!(stage.cx.cx.opened_url(), Some(url));
    Ok(())
}
