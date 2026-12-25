//! Fingers go through GPUI's own recognizer, as on the iPad.
use super::{
    stage::{NO_MODS, Stage, app, at, close, region, regions},
    support::Outcome,
};
use gpui::TouchPhase;
use std::time::{Duration, Instant};
use yebisu_scene_client::Modifier;
use yebisu_scene_wire::{Button, ClientControl, HostControl, Kinds, Mods, Notes, Phase};

const LEFT: Button = Button::Left;

fn press(x: f32, y: f32, clicks: u8, mods: Mods) -> ClientControl {
    ClientControl::Press {
        win: 1,
        x,
        y,
        button: LEFT,
        clicks,
        mods,
    }
}

fn release(x: f32, y: f32, clicks: u8, mods: Mods) -> ClientControl {
    ClientControl::Release {
        win: 1,
        x,
        y,
        button: LEFT,
        clicks,
        mods,
    }
}

fn hears(stage: &mut Stage, wanted: &[ClientControl]) -> Outcome {
    for wanted in wanted {
        assert_eq!(stage.said()?, *wanted);
    }
    stage.silence()
}

/// A button, a divider, and a list that scrolls.
fn desk() -> Notes {
    regions(vec![
        region(0, 0, 900, 656, Kinds::PRESS),
        region(100, 100, 40, 30, Kinds::CLICK),
        region(400, 0, 6, 600, Kinds::PRESS | Kinds::HOVER),
        region(500, 0, 300, 600, Kinds::SCROLL | Kinds::MORE_BELOW),
    ])
}

#[test]
fn a_tap_becomes_a_press_and_a_release() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    stage.tap(110.0, 115.0);
    hears(
        &mut stage,
        &[
            press(110.0, 115.0, 1, NO_MODS),
            release(110.0, 115.0, 1, NO_MODS),
        ],
    )?;
    // A little beside the button is meant for the button, and both messages
    // say so.
    stage.wait(Duration::from_secs(1));
    stage.tap(300.0, 300.0);
    stage.said()?;
    stage.said()?;
    stage.tap(95.0, 115.0);
    let (down, up) = (stage.said()?, stage.said()?);
    assert_eq!(down, press(102.0, 115.0, 1, NO_MODS));
    assert_eq!(up, release(102.0, 115.0, 1, NO_MODS));
    // The second of two quick taps says that it is one.
    stage.tap(110.0, 115.0);
    assert_eq!(stage.said()?, press(110.0, 115.0, 2, NO_MODS));
    Ok(())
}

#[test]
fn a_tap_beside_the_picture_reaches_nothing() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    // On the bar, which is above the picture.
    stage.tap(300.0, -20.0);
    stage.silence()
}

#[test]
fn an_armed_modifier_counts_for_one_tap() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    stage.act(|this, _, cx| this.row_modifier(Modifier::Ctrl, cx));
    let ctrl = Mods {
        ctrl: true,
        ..NO_MODS
    };
    let on = ClientControl::Modifiers { win: 1, mods: ctrl };
    let off = ClientControl::Modifiers {
        win: 1,
        mods: NO_MODS,
    };
    stage.tap(110.0, 115.0);
    let wanted = [
        on,
        press(110.0, 115.0, 1, ctrl),
        release(110.0, 115.0, 1, ctrl),
        off,
    ];
    hears(&mut stage, &wanted)?;
    stage.tap(600.0, 50.0);
    assert_eq!(stage.said()?, press(600.0, 50.0, 1, NO_MODS));
    Ok(())
}

#[test]
fn a_finger_on_a_divider_drags_it() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    // Four points beside it; the button goes down on the divider itself.
    stage.touch(TouchPhase::Started, at(410.0, 200.0));
    stage.silence()?;
    stage.touch(TouchPhase::Moved, at(440.0, 200.0));
    let moved = |x: f32| ClientControl::Move {
        win: 1,
        x,
        y: 200.0,
        button: Some(LEFT),
        mods: NO_MODS,
    };
    assert_eq!(stage.said()?, press(403.0, 200.0, 1, NO_MODS));
    assert_eq!(stage.said()?, moved(440.0));
    // Also where there is no picture any more.
    stage.touch(TouchPhase::Moved, at(950.0, 200.0));
    stage.touch(TouchPhase::Ended, at(950.0, 200.0));
    assert_eq!(stage.said()?, moved(950.0));
    assert_eq!(stage.said()?, release(950.0, 200.0, 1, NO_MODS));
    stage.silence()?;

    // A finger that stays is a tap, also a double one, and one that is taken
    // away in the middle of a drag lets go where it was.
    stage.tap(403.0, 100.0);
    stage.wait(Duration::from_millis(100));
    stage.tap(403.0, 100.0);
    let wanted = [
        press(403.0, 100.0, 1, NO_MODS),
        release(403.0, 100.0, 1, NO_MODS),
        press(403.0, 100.0, 2, NO_MODS),
        release(403.0, 100.0, 2, NO_MODS),
    ];
    hears(&mut stage, &wanted)?;
    stage.touch(TouchPhase::Started, at(403.0, 100.0));
    stage.touch(TouchPhase::Moved, at(420.0, 200.0));
    stage.touch(TouchPhase::Cancelled, at(0.0, 0.0));
    let wanted = [
        press(403.0, 100.0, 1, NO_MODS),
        moved(420.0),
        release(420.0, 200.0, 1, NO_MODS),
    ];
    hears(&mut stage, &wanted)
}

#[test]
fn a_finger_that_rests_is_a_long_press_or_a_drag() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    let long = |x: f32, y: f32| ClientControl::LongPress { win: 1, x, y };
    for x in [600.0, 403.0] {
        // On a list, and on what drags at once.
        stage.touch(TouchPhase::Started, at(x, 80.0));
        stage.wait(Duration::from_millis(600));
        stage.silence()?;
        stage.touch(TouchPhase::Ended, at(x, 80.0));
        hears(&mut stage, &[long(x, 80.0)])?;
    }
    // Rested and then moved: a list that could only scroll drags.
    stage.touch(TouchPhase::Started, at(600.0, 80.0));
    stage.wait(Duration::from_millis(600));
    stage.touch(TouchPhase::Moved, at(600.0, 120.0));
    stage.touch(TouchPhase::Ended, at(600.0, 120.0));
    let moved = ClientControl::Move {
        win: 1,
        x: 600.0,
        y: 120.0,
        button: Some(LEFT),
        mods: NO_MODS,
    };
    let wanted = [
        press(600.0, 80.0, 1, NO_MODS),
        moved,
        release(600.0, 120.0, 1, NO_MODS),
    ];
    hears(&mut stage, &wanted)
}

/// The phase and the way of a scroll step; the place must be that of its start.
fn step(control: &ClientControl) -> Outcome<(Phase, f32)> {
    match control {
        ClientControl::Scroll {
            win: 1,
            x,
            y,
            dx,
            dy,
            phase,
            ..
        } if close(*x, 600.0) && close(*y, 300.0) && close(*dx, 0.0) => Ok((*phase, *dy)),
        other => Err(format!("no step from the start: {other:?}").into()),
    }
}

/// Swipes up until GPUI gives the list a fling; it measures speed by the clock on
/// the wall, which a busy machine can stop.
fn fling(stage: &mut Stage) -> Outcome<Vec<(Phase, f32)>> {
    for _ in 0..20 {
        stage.touch(TouchPhase::Started, at(600.0, 300.0));
        for y in [280.0, 255.0, 225.0, 190.0] {
            let until = Instant::now() + Duration::from_millis(4);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            stage.touch(TouchPhase::Moved, at(603.0, y));
        }
        stage.touch(TouchPhase::Ended, at(603.0, 190.0));
        let mut steps = Vec::new();
        while steps.last().is_none_or(|(phase, _)| *phase != Phase::Ended) {
            steps.push(step(&stage.said()?)?);
        }
        std::thread::sleep(Duration::from_millis(30));
        if frame(stage) > 0 {
            return Ok(steps);
        }
    }
    Err("no swipe was quick enough".into())
}

/// The display shows one more frame; how many callbacks waited for it.
fn frame(stage: &mut Stage) -> usize {
    let waited = stage.cx.update(|window, cx| window.simulate_next_frame(cx));
    stage.cx.run_until_parked();
    waited
}

#[test]
fn a_pan_scrolls_and_goes_on_by_itself() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    let steps = fling(&mut stage)?;
    assert_eq!(steps.first().map(|step| step.0), Some(Phase::Began));
    let way: f32 = steps.iter().map(|(_, dy)| dy).sum();
    assert!(close(way, -110.0), "as far as the finger went: {way}");

    // The iPad makes the momentum, so a slow link cannot make it uneven.
    let (phase, dy) = step(&stage.said()?)?;
    assert_eq!(phase, Phase::Momentum);
    assert!(dy < 0.0);
    // The host finds the end of the list. The fling ends at once, and the next
    // tap is a tap.
    stage.host.say(&HostControl::ScrollEdge { win: 1 })?;
    let mut last = phase;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(5));
        if frame(&mut stage) == 0 {
            break;
        }
    }
    while last != Phase::Ended {
        (last, _) = step(&stage.said()?)?;
    }
    assert_eq!(frame(&mut stage), 0, "no fling is left");
    stage.silence()?;
    stage.tap(110.0, 115.0);
    assert_eq!(stage.said()?, press(110.0, 115.0, 1, NO_MODS));
    Ok(())
}

#[test]
fn a_finger_lands_in_the_window_on_top() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.show(1, 2, desk())?;
    stage.host.open(2, false)?;
    let mut small = stage.viewport()?;
    (small.width, small.height) = (400, 200);
    stage.show_sized(2, 3, Notes::default(), small)?;
    // It is 200 by 100 points in the middle of a picture of 900 by 656.
    stage.tap(450.0, 328.0);
    let ClientControl::Press { win, x, y, .. } = stage.said()? else {
        return Err("no press".into());
    };
    assert_eq!(win, 2);
    assert!(close(x, 100.0) && close(y, 50.0), "{x} {y}");
    stage.said()?;
    stage.tap(110.0, 115.0);
    assert_eq!(stage.said()?, press(110.0, 115.0, 1, NO_MODS));
    Ok(())
}
