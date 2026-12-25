//! Compositions: only a mark for the host, painted at the caret of the picture on
//! the screen, where the system also puts its candidates.
use super::{
    stage::{Stage, TOP, app, area, close, field},
    support::Outcome,
};
use crate::{remote_scene::RemoteSurface, shell::style::color};
use gpui::{Bounds, EntityInputHandler as _, Pixels, ScaledPixels, TextInputConfiguration, px};
use yebisu_scene_wire::{ClientControl, Notes};

fn mark(stage: &mut Stage, text: &str) {
    stage.act(|this, window, cx| {
        this.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

fn commit(stage: &mut Stage, text: &str) {
    stage.act(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
}

fn candidates(stage: &mut Stage, from: usize, to: usize) -> Option<Bounds<Pixels>> {
    stage.act(|this, window, cx| this.bounds_for_range(from..to, Bounds::default(), window, cx))
}

fn composition(this: &RemoteSurface) -> &str {
    &this.ime.input.text
}

/// What the frame on the screen painted in a colour that only the composition
/// uses.
fn painted(stage: &mut Stage, wanted: u32) -> Vec<Bounds<ScaledPixels>> {
    let wanted = gpui::Hsla::from(gpui::rgb(wanted));
    let quads = stage.cx.update(|window, _| window.painted_quads());
    let own = quads
        .into_iter()
        .filter(|quad| quad.background.as_solid() == Some(wanted));
    own.map(|quad| quad.bounds).collect()
}

#[test]
fn a_composition_stays_here_and_its_text_is_sent_once() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, field(100, 50))?;
    for text in ["n", "に", "にほ", "にほん"] {
        mark(&mut stage, text);
    }
    assert_eq!(stage.said()?, ClientControl::Marked { win: 1 });
    stage.silence()?;
    let marked = stage.act(|this, window, cx| this.marked_text_range(window, cx));
    assert_eq!(marked, Some(0..3));
    commit(&mut stage, "日本");
    let text = "日本".to_owned();
    assert_eq!(stage.said()?, ClientControl::Commit { win: 1, text });
    stage.silence()?;
    assert_eq!(stage.read(|this| composition(this).to_owned()), "");
    // Given up.
    mark(&mut stage, "か");
    mark(&mut stage, "");
    assert_eq!(stage.said()?, ClientControl::Marked { win: 1 });
    assert_eq!(stage.said()?, ClientControl::Unmark { win: 1 });
    // Finished text without a composition, as from the software keyboard.
    commit(&mut stage, "abc");
    let text = "abc".to_owned();
    assert_eq!(stage.said()?, ClientControl::Commit { win: 1, text });
    stage.silence()
}

#[test]
fn the_candidates_are_where_the_composition_is_painted() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    for (shade, x, y) in [(2, 100, 50), (3, 420, 300)] {
        stage.show(1, shade, field(x, y))?;
        // Before a composition the system asks for the caret alone.
        let caret = candidates(&mut stage, 0, 0).ok_or("no caret")?;
        assert_eq!(f32::from(caret.origin.x), f32::from(x));
        assert_eq!(f32::from(caret.origin.y), f32::from(y) + TOP);
        assert_eq!(f32::from(caret.size.height), 20.0);
        mark(&mut stage, "にほん");
        let quads = painted(&mut stage, color::RAISED);
        let back = quads
            .iter()
            .find(|quad| close(quad.origin.x.as_f32(), f32::from(x) * 2.0))
            .ok_or("no composition painted at the caret")?;
        let whole = candidates(&mut stage, 0, 3).ok_or("no candidates")?;
        let twice = |length: Pixels| f32::from(length) * 2.0;
        assert!(close(back.origin.x.as_f32(), twice(whole.origin.x)));
        assert!(close(back.origin.y.as_f32(), twice(whole.origin.y)));
        assert!((back.size.width.as_f32() - twice(whole.size.width)).abs() <= 1.0);
        assert!(close(back.size.height.as_f32(), twice(whole.size.height)));
        // The part of a syllable is inside, and the mark for it is painted there.
        let last = candidates(&mut stage, 2, 3).ok_or("no candidates")?;
        assert!(last.left() > whole.left() && close(last.right().into(), whole.right().into()));
        commit(&mut stage, "");
    }
    Ok(())
}

#[test]
fn the_caret_of_the_next_picture_moves_the_composition() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, field(100, 50))?;
    mark(&mut stage, "に");
    stage.show(1, 3, field(100, 90))?;
    let caret = candidates(&mut stage, 0, 1).ok_or("no candidates")?;
    assert_eq!(f32::from(caret.origin.y), 90.0 + TOP);
    assert_eq!(stage.read(|this| composition(this).to_owned()), "に");
    // Near the right edge it moves back so that all of it can be seen.
    stage.show(1, 4, field(895, 90))?;
    let caret = candidates(&mut stage, 0, 1).ok_or("no candidates")?;
    assert!(caret.right() <= px(900.0) && caret.left() < px(895.0));
    Ok(())
}

#[test]
fn a_window_that_opens_ends_the_composition() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, field(100, 50))?;
    mark(&mut stage, "に");
    assert_eq!(stage.said()?, ClientControl::Marked { win: 1 });
    stage.host.open(2, true)?;
    stage.show(2, 3, field(10, 10))?;
    assert_eq!(stage.read(|this| composition(this).to_owned()), "");
    // What the input method still sends is a text for the window in front.
    commit(&mut stage, "に");
    let text = "に".to_owned();
    assert_eq!(stage.said()?, ClientControl::Commit { win: 2, text });
    Ok(())
}

#[test]
fn a_composition_without_a_field_ends_as_keys() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.act(|this, window, cx| this.toggle_keyboard(window, cx));
    mark(&mut stage, "k");
    mark(&mut stage, "か");
    commit(&mut stage, "か");
    assert_eq!(stage.said()?, ClientControl::Marked { win: 1 });
    // The host types nothing for a key while a composition is open.
    assert_eq!(stage.said()?, ClientControl::Unmark { win: 1 });
    let ClientControl::KeyDown { key, text, .. } = stage.said()? else {
        return Err("no key".into());
    };
    assert_eq!((key.as_str(), text.as_deref()), ("か", Some("か")));
    Ok(())
}

#[test]
fn a_field_without_a_caret_still_has_a_place_for_candidates() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let notes = Notes {
        accepts_text: true,
        ..Notes::default()
    };
    stage.show(1, 2, notes)?;
    let caret = candidates(&mut stage, 0, 0).ok_or("no place")?;
    let picture = stage.read(|this| this.fit).ok_or("no fit")?.bounds;
    assert!(f32::from(caret.bottom()) < picture.y + picture.height);
    assert!(caret.size.height > px(0.0));
    // A caret of no height, too.
    let mut flat = field(10, 10);
    flat.caret = Some(area(10, 10, 0, 0));
    stage.show(1, 3, flat)?;
    assert!(candidates(&mut stage, 0, 0).is_some_and(|it| it.size.height > px(0.0)));
    let configuration = stage.act(|this, window, cx| this.text_input_configuration(window, cx));
    assert_eq!(
        configuration,
        TextInputConfiguration::default(),
        "as in the terminal"
    );
    Ok(())
}
