//! Pictures with parts that take long to make, and hosts that want too much.
use super::{
    stage::{Stage, app},
    support::{self, Outcome},
};
use crate::remote_scene::{Around, RemoteSurface};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_scene_client::Status;
use yebisu_scene_wire::{
    Area, Background, ClientControl, ClientMessage, Contour, HostControl, Notes, Op, Paint,
    PathShape, Rgba, Scene, Segment, read_message,
};

/// The stand-in picture of `shade` with an outline that no other has.
fn outlined(stage: &Stage, win: u32, shade: u8) -> Outcome<Scene> {
    let viewport = stage.viewport()?;
    let mut scene = support::picture(win, viewport, shade, 4);
    let side = f32::from(shade) + 10.0;
    let line = |to| Segment::Line { to };
    let contour = Contour {
        start: [0.0, 0.0],
        segments: vec![line([side, 0.0]), line([0.0, side])],
    };
    let shape = PathShape::new(false, [0.0, 0.0, side, side], vec![contour])?;
    scene.paths.insert(u32::from(shade), Arc::new(shape));
    scene.ops.push(Op {
        clip: Area::window(viewport.width, viewport.height),
        group: true,
        paint: Paint::Path {
            path: shade.into(),
            x: 300,
            y: 300,
            background: Background::Solid(Rgba::new(1, 2, 3, 255)),
        },
    });
    Ok(scene)
}

/// The next step of the app, until a worker has something to do.
fn until_making(stage: &mut Stage) -> Outcome {
    let end = Instant::now() + support::PATIENCE;
    while !stage.read(|this| this.kitchen.is_making()) {
        if !stage.cx.executor().tick() {
            std::thread::sleep(Duration::from_micros(200));
        }
        assert!(Instant::now() < end, "nothing was ordered");
    }
    Ok(())
}

/// The old picture stays, whole, until the new one is whole.
#[test]
fn a_picture_waits_for_its_outlines_and_the_app_does_not() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let scene = outlined(&stage, 1, 5)?;
    let bytes = stage.host.encode(&scene, &Notes::default())?;
    stage.host.write(&bytes)?;
    until_making(&mut stage)?;
    assert_eq!(stage.read(RemoteSurface::shade), Some(1));
    // Two more meanwhile: only the newest is made next.
    for shade in [6, 7] {
        let scene = outlined(&stage, 1, shade)?;
        let bytes = stage.host.encode(&scene, &Notes::default())?;
        stage.host.write(&bytes)?;
    }
    stage.until("the newest", |this| this.shade() == Some(7))?;
    assert_eq!(stage.read(|this| this.omitted), 0);
    // The host may go on: what was passed over holds nothing up.
    stage.host.wait_ready()?;
    stage.show(1, 9, Notes::default())
}

/// A window goes away while its picture is made, and a lost link takes all.
#[test]
fn what_is_made_for_nobody_is_dropped() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.host.open(2, false)?;
    let scene = outlined(&stage, 2, 5)?;
    let bytes = stage.host.encode(&scene, &Notes::default())?;
    stage.host.write(&bytes)?;
    until_making(&mut stage)?;
    stage.host.say(&HostControl::Closed { win: 2 })?;
    stage.until("the end of it", |this| {
        !this.kitchen.is_making() && this.screen.windows().len() == 1
    })?;
    assert_eq!(stage.read(|this| this.screen.layers().len()), 1);
    stage.host.wait_ready()?;

    let scene = outlined(&stage, 1, 6)?;
    let bytes = stage.host.encode(&scene, &Notes::default())?;
    stage.host.write(&bytes)?;
    until_making(&mut stage)?;
    stage.act(|this, window, cx| this.close(window, cx));
    assert!(stage.read(|this| !this.kitchen.is_making() && this.store.len() == 0));
    Ok(())
}

/// The words of a stopped window stand until a later picture, not until one that
/// was still being made when the host said them.
#[test]
fn a_picture_from_before_the_words_does_not_take_them_back() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let scene = outlined(&stage, 1, 5)?;
    let bytes = stage.host.encode(&scene, &Notes::default())?;
    stage.host.write(&bytes)?;
    let text = "Herdr's window ended five times.".to_owned();
    stage.host.say(&HostControl::Error { text })?;
    stage.until("the picture", |this| this.shade() == Some(5))?;
    stage.until("the words", |this| this.notice.said.is_some())?;
    stage.cx.run_until_parked();
    assert!(stage.read(|this| this.notice.said.is_some()));
    stage.show(1, 6, Notes::default())?;
    assert!(stage.read(|this| this.notice.said.is_none()));
    Ok(())
}

/// A window that stands still is painted once, not for every answered ping.
#[test]
fn a_still_picture_is_not_painted_again() -> Outcome {
    let mut app = app();
    let around = Around {
        hardware_keyboard: true,
        ..Around::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    stage.cx.run_until_parked();
    let before = stage.read(RemoteSurface::painted);
    let end = Instant::now() + Duration::from_secs(1);
    let mut stream = stage.host.stream.try_clone()?;
    let timeout = Some(Duration::from_millis(20));
    stream.set_read_timeout(timeout)?;
    let mut answered = 0;
    while Instant::now() < end {
        if let Ok(Some(message)) = read_message(&mut stream)
            && let ClientMessage::Control(ClientControl::Ping { n }) =
                ClientMessage::read(&message)?
        {
            stage.host.say(&HostControl::Pong { n })?;
            answered += 1;
        }
        stage.cx.run_until_parked();
    }
    assert!(answered >= 3, "{answered}");
    assert_eq!(stage.read(|this| this.status), Status::Online);
    assert_eq!(stage.read(RemoteSurface::painted), before);
    Ok(())
}
