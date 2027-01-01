//! A trackpad or a mouse: every place is exact, and hovering is said.
use super::{
    stage::{NO_MODS, Stage, app, at, no_keys, region, regions},
    support::Outcome,
};
use gpui::{
    CursorStyle, Modifiers, MouseButton, MouseExitEvent, ScrollDelta, ScrollEvent, TouchPhase,
    point, px,
};
use yebisu_scene_wire::{Button, ClientControl, HostControl, Kinds, Mods, Phase};

fn moved(x: f32, y: f32, button: Option<Button>) -> ClientControl {
    ClientControl::Move {
        win: 1,
        x,
        y,
        button,
        mods: NO_MODS,
    }
}

#[test]
fn a_pointer_hovers_and_clicks_exactly_there() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, regions(vec![region(100, 100, 40, 30, Kinds::CLICK)]))?;
    stage
        .cx
        .simulate_mouse_move(at(95.0, 115.0), None, no_keys());
    assert_eq!(stage.said()?, moved(95.0, 115.0, None));
    let shift = Modifiers {
        shift: true,
        ..no_keys()
    };
    let mods = Mods {
        shift: true,
        ..NO_MODS
    };
    stage.cx.simulate_click(at(95.0, 115.0), shift);
    assert_eq!(stage.said()?, ClientControl::Modifiers { win: 1, mods });
    // Not moved to the button beside it, as a finger's tap would be.
    let ClientControl::Press { x, mods: heard, .. } = stage.said()? else {
        return Err("no press".into());
    };
    assert_eq!((x, heard), (95.0, mods));
    stage.said()?;
    // The pointer goes to the bar, and off the window.
    stage.cx.simulate_mouse_move(at(95.0, 115.0), None, shift);
    stage.said()?;
    stage
        .cx
        .simulate_mouse_move(at(95.0, -10.0), None, no_keys());
    assert_eq!(stage.said()?, ClientControl::Leave { win: 1 });
    stage.cx.simulate_event(MouseExitEvent::default());
    stage.silence()
}

#[test]
fn a_right_button_and_a_drag_are_what_they_are() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage
        .cx
        .simulate_mouse_down(at(10.0, 20.0), MouseButton::Right, no_keys());
    stage
        .cx
        .simulate_mouse_up(at(10.0, 20.0), MouseButton::Right, no_keys());
    let ClientControl::Press { button, .. } = stage.said()? else {
        return Err("no press".into());
    };
    assert_eq!(button, Button::Right);
    stage.said()?;
    let left = MouseButton::Left;
    stage
        .cx
        .simulate_mouse_down(at(10.0, 20.0), left, no_keys());
    stage.said()?;
    stage
        .cx
        .simulate_mouse_move(at(30.0, 20.0), left, no_keys());
    assert_eq!(stage.said()?, moved(30.0, 20.0, Some(Button::Left)));
    stage.cx.simulate_mouse_up(at(-5.0, 20.0), left, no_keys());
    let ClientControl::Release { x, y, .. } = stage.said()? else {
        return Err("no release".into());
    };
    assert_eq!((x, y), (-5.0, 20.0), "also outside the picture");
    stage.silence()
}

/// A button that is down when something comes between has not been let go of by
/// the person: what is under it must not act.
#[test]
fn an_interrupted_press_clicks_nothing() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let (there, button, keys) = (at(50.0, 60.0), MouseButton::Left, no_keys());
    for hides in [false, true] {
        stage.cx.simulate_mouse_down(there, button, keys);
        assert!(matches!(stage.said()?, ClientControl::Press { .. }));
        stage.act(|this, _, cx| {
            if hides {
                this.leave_screen(true, cx);
            } else {
                // As when a sheet of yebisu takes the keys.
                this.let_go(cx);
            }
        });
        assert_eq!(stage.said()?, ClientControl::Leave { win: 1 });
        if hides {
            assert!(matches!(
                stage.said()?,
                ClientControl::Visible { on: false, .. }
            ));
        }
        stage.cx.simulate_mouse_up(there, button, keys);
        stage.silence()?;
    }
    Ok(())
}

#[test]
fn a_wheel_and_a_trackpad_scroll_under_the_pointer() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let turn = |stage: &mut Stage, x: f32, touch_phase, delta| {
        stage.cx.simulate_event(ScrollEvent {
            position: at(x, 50.0),
            delta,
            touch_phase,
            ..ScrollEvent::default()
        });
        stage.said()
    };
    let scroll = |x: f32, dy: f32, phase| ClientControl::Scroll {
        win: 1,
        x,
        y: 50.0,
        dx: 0.0,
        dy,
        phase,
        mods: NO_MODS,
    };
    // A wheel has no phases; each notch is where the pointer is then.
    let notch = ScrollDelta::Lines(point(0.0, -3.0));
    for x in [40.0, 80.0] {
        let heard = turn(&mut stage, x, TouchPhase::Moved, notch)?;
        assert_eq!(heard, scroll(x, -60.0, Phase::Moved));
    }
    let step = ScrollDelta::Pixels(point(px(0.0), px(7.0)));
    let heard = turn(&mut stage, 40.0, TouchPhase::Started, step)?;
    assert_eq!(heard, scroll(40.0, 7.0, Phase::Began));
    // What it began on keeps it.
    let heard = turn(&mut stage, 90.0, TouchPhase::Moved, step)?;
    assert_eq!(heard, scroll(40.0, 7.0, Phase::Moved));
    let heard = turn(&mut stage, 90.0, TouchPhase::Ended, step)?;
    assert_eq!(heard, scroll(40.0, 7.0, Phase::Ended));
    let heard = turn(&mut stage, 90.0, TouchPhase::Moved, notch)?;
    assert_eq!(heard, scroll(90.0, -60.0, Phase::Moved));
    stage.silence()
}

#[test]
fn the_pointer_has_the_shape_the_host_says() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    for (name, style) in [
        ("PointingHand", CursorStyle::PointingHand),
        ("ResizeColumn", CursorStyle::ResizeColumn),
        ("something new", CursorStyle::Arrow),
    ] {
        let style_name = name.to_owned();
        stage.host.say(&HostControl::Cursor { style: style_name })?;
        stage.host.say(&HostControl::Cursor {
            style: name.to_owned(),
        })?;
        stage.until(name, |this| this.cursor == style)?;
    }
    Ok(())
}
