//! A recording is played as the Simulator's check plays it.
use super::*;
use crate::remote_scene::{
    RemoteSurface,
    tests::support::{Outcome, PATIENCE, record, recorded},
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px, size};
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use yebisu_scene_client::Timing;
use yebisu_scene_wire::{Notes, Scene};

fn frames() -> Outcome<Vec<(Scene, Notes)>> {
    let mut all = recorded::unpack(recorded::APP)?;
    let last = all.pop().ok_or("no frames")?;
    let middle = all.swap_remove(all.len() / 2);
    Ok(vec![all.swap_remove(0), middle, last])
}

#[test]
fn a_recording_is_read_as_it_was_written() -> Outcome {
    let frames = frames()?;
    let recording = Recording::read(&record::recording(&frames)?)?;
    let (first, _) = frames.first().ok_or("no frame")?;
    let viewport = recording.viewport;
    assert_eq!((viewport.width, viewport.scale), (first.width, first.scale));
    assert_eq!(recording.frames.len(), 3);
    for (own, (scene, notes)) in recording.frames.iter().zip(&frames) {
        assert_eq!(own.scene.window, scene.window);
        assert_eq!(*own.notes, *notes);
    }
    Ok(())
}

#[test]
fn a_broken_file_is_an_error_and_no_window() -> Outcome {
    let whole = record::recording(&frames()?)?;
    assert!(matches!(Recording::read(b""), Err(Error::Size(_))));
    assert!(matches!(Recording::read(b"{}\n"), Err(Error::Wire(_))));
    let head = whole
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("no line")?;
    let size = whole.get(..=head).ok_or("no line")?;
    assert!(matches!(Recording::read(size), Err(Error::Empty)));
    let cut = whole.get(..whole.len() - 5).ok_or("too short")?;
    assert!(matches!(Recording::read(cut), Err(Error::Wire(_))));
    Ok(())
}

/// Waits until the picture in front has this many operations.
fn until(
    surface: &gpui::Entity<RemoteSurface>,
    cx: &mut VisualTestContext,
    operations: usize,
) -> Outcome {
    let end = Instant::now() + PATIENCE;
    loop {
        cx.run_until_parked();
        let shown = surface.read_with(cx, |this, _| {
            this.screen.front().map(|shown| shown.scene().ops.len())
        });
        if shown == Some(operations) {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(format!("{shown:?} instead of {operations}").into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn each_tap_shows_the_next_picture_in_its_own_size() -> Outcome {
    let recording = Recording::read(&record::recording(&frames()?)?)?;
    let operations: Vec<usize> = recording
        .frames
        .iter()
        .map(|frame| frame.scene.ops.len())
        .collect();
    let viewport = recording.viewport;
    let heard: Arc<Mutex<Vec<ClientControl>>> = Arc::default();
    let kept = heard.clone();
    let hear: Hear = Arc::new(move |control| {
        kept.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(control.clone());
    });
    let dial = dial(Arc::new(recording), hear);
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let (surface, cx) = cx.add_window_view(|_, cx| RemoteSurface {
        fixed: Some(viewport),
        ..RemoteSurface::new("Recording", dial, Timing::default(), cx)
    });
    // Larger than the recording, as the iPad Pro of the check.
    cx.simulate_resize(size(px(1376.0), px(1032.0)));
    for next in [1, 2, 0] {
        let at = operations.get((next + 2) % 3).ok_or("no picture")?;
        until(&surface, cx, *at)?;
        cx.simulate_click(point(px(700.0), px(500.0)), Modifiers::default());
        until(&surface, cx, *operations.get(next).ok_or("no picture")?)?;
    }
    let place = surface.read_with(cx, |this, _| this.place_of(1));
    let place = place.ok_or("no place")?;
    // One pixel of the recording for one of the screen, in the middle.
    assert!((place.per_pixel() - 0.5).abs() < 1e-6);
    assert!((place.bounds.x - 91.0).abs() < 0.6, "{:?}", place.bounds);
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
    let ClientControl::Hello { width, height, .. } = heard.first().ok_or("silence")? else {
        return Err("it did not say hello first".into());
    };
    assert_eq!((*width, *height), (viewport.width, viewport.height));
    let presses = heard
        .iter()
        .filter(|control| matches!(control, ClientControl::Press { .. }));
    assert_eq!(presses.count(), 3);
    Ok(())
}
