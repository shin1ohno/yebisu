//! The life of a link: greeting, pictures, input, sizes, pauses, refusals.

mod support;

use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

use support::{
    Host, Network, Outcome, PATIENCE, Ui, VIEWPORT, arrival, client, connected, eventually,
    picture, quick,
    recorded::{APP, unpack},
    rung,
};
use yebisu_scene_client::{
    Error, Fault, Halves, Link, MAX_WAITING_EVENTS, MAX_WAITING_INPUT, Status, Timing,
};
use yebisu_scene_wire::{
    Area, Button, ClientControl, ClientMessage, FrameEncoder, HostControl, Kinds, Mods, Notes,
    Pick, Region, Viewport,
};

fn press(win: u32, x: f32) -> ClientControl {
    ClientControl::Press {
        win,
        x,
        y: 4.0,
        button: Button::Left,
        clicks: 1,
        mods: Mods::default(),
    }
}

#[test]
fn it_greets_shows_and_answers() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    let expected = ClientControl::Hello {
        version: "test".to_owned(),
        width: 200,
        height: 160,
        scale: 2.0,
        dark: true,
        locale: "ja-JP".to_owned(),
        reduce_motion: false,
    };
    assert_eq!(host.hello, Some(expected));
    host.show(&picture(1, VIEWPORT, 11, 3))?;
    ui.until_shade(11)?;
    assert!([Status::Connecting, Status::Online].ends_with(&ui.seen));
    assert_eq!(ui.news.connection, 1);
    let about = ui.news.host.clone().ok_or("no host")?;
    assert_eq!(
        (about.version.as_str(), about.herdr.as_str()),
        ("host", "0.1.21")
    );
    assert_eq!(ui.screen.title(), Some("window 1"));
    assert_eq!(host.next()?, ClientMessage::Ack(1));

    let shown = ui.screen.front().ok_or("nothing live")?;
    assert_eq!((shown.epoch(), shown.window()), (1, 1));
    shown.uplink().send(press(1, 3.5))?;
    assert_eq!(host.control()?, press(1, 3.5));
    // It comes with the next news and wakes nobody by itself.
    let end = Instant::now() + PATIENCE;
    while ui.news.round_trip.is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1));
        ui.take();
    }
    assert!(ui.news.round_trip.is_some());
    Ok(())
}

fn key(at: usize) -> ClientControl {
    ClientControl::KeyDown {
        win: 1,
        key: at.to_string(),
        text: None,
        repeat: false,
        mods: Mods::default(),
    }
}

#[test]
fn input_arrives_whole_and_in_order() -> Outcome {
    let (ui, mut host, _hosts) = connected()?;
    let uplink = ui.link.uplink().ok_or("no uplink")?;
    for round in 0..20 {
        // With the text after them, as many as may wait.
        let keys = (1..MAX_WAITING_INPUT).map(|at| key(round * 1000 + at));
        for key in keys.clone() {
            uplink.send(key)?;
        }
        uplink.commit(1, &format!("text {round}"))?;
        for key in keys {
            assert_eq!(host.control()?, key);
        }
        let text = format!("text {round}");
        assert_eq!(host.control()?, ClientControl::Commit { win: 1, text });
    }
    Ok(())
}

#[test]
fn a_recorded_session_arrives_as_it_was() -> Outcome {
    let frames = unpack(APP).map_err(|error| error.to_string())?;
    let (first, _) = frames.first().ok_or("no frames")?;
    let viewport = Viewport {
        width: first.width,
        height: first.height,
        scale: first.scale,
    };
    let (mut ui, mut host, _hosts) = connected()?;
    ui.link.resize(viewport)?;
    let resized = host.control()?;
    assert_eq!(resized.viewport(), Some(viewport));
    let mut shown = 0;
    let mut last = 0;
    for (scene, notes) in &frames {
        // The same scene through a codec with nothing in between.
        let mut alone = FrameEncoder::new(1, viewport)?;
        let ops = alone.encode(scene, notes)?.ok_or("empty")?;
        assert_eq!(ops.omitted, 0);
        host.wait_ready()?;
        let Some(encoded) = host
            .encoder
            .as_mut()
            .ok_or("encoder")?
            .encode(scene, notes)?
        else {
            continue;
        };
        host.write(&encoded.bytes)?;
        ui.until(|ui| {
            let live = ui.screen.front();
            live.is_some_and(|live| *live.notes() == *notes && live.frame().id >= last)
        })?;
        let live = ui.screen.front().ok_or("nothing live")?;
        last = live.frame().id;
        assert_eq!(live.scene().ops.len(), encoded.copied + encoded.literal);
        shown += 1;
    }
    println!("{shown} recorded frames shown, the last with id {last}");
    assert!(shown > 40, "{shown}");
    assert_eq!(ui.news.connection, 1, "one connection for all of them");
    Ok(())
}

#[test]
fn a_new_size_starts_an_epoch_and_old_frames_are_not_mixed_in() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    host.show(&picture(1, VIEWPORT, 1, 5))?;
    ui.until_shade(1)?;
    let larger = Viewport {
        width: 300,
        ..VIEWPORT
    };
    ui.link.resize(larger)?;
    // Sent before the host has read of the new size.
    let late = host.encode(&picture(1, VIEWPORT, 2, 5), &Notes::default())?;
    host.write(&late)?;
    let resize = ClientControl::Resize {
        width: 300,
        height: 160,
        scale: 2.0,
    };
    assert_eq!(host.control()?, resize);
    assert_eq!(host.epoch, 2);
    host.show(&picture(1, larger, 3, 5))?;
    ui.until_shade(3)?;
    let live = ui.screen.front().ok_or("nothing live")?;
    assert_eq!((live.epoch(), live.scene().width), (2, 300));
    assert_eq!(ui.news.connection, 1);
    // The same size again is no news to the host, nor is the same appearance.
    ui.link.resize(larger)?;
    ui.link.set_appearance(true, false);
    ui.link.set_appearance(false, true);
    let appearance = ClientControl::Appearance {
        dark: false,
        reduce_motion: true,
    };
    assert_eq!(host.control()?, appearance);
    Ok(())
}

#[test]
fn a_size_no_window_can_have_is_refused() -> Outcome {
    let (ui, _host, _hosts) = connected()?;
    for (width, scale) in [(0, 2.0), (9000, 2.0), (200, 0.0), (200, f32::NAN)] {
        let viewport = Viewport {
            width,
            height: 160,
            scale,
        };
        assert!(matches!(ui.link.resize(viewport), Err(Error::Wire(_))));
    }
    Ok(())
}

#[test]
fn a_painted_frame_is_acknowledged_once_for_all_before_it() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    ui.paints = false;
    // Input marks what the host hears until then.
    let next_is_press = |ui: &Ui, host: &mut Host, x: f32| -> Outcome {
        let live = ui.screen.front().ok_or("nothing live")?;
        live.uplink().send(press(1, x))?;
        assert_eq!(host.next()?, ClientMessage::Control(press(1, x)));
        Ok(())
    };
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    // New notes under the same picture do not make it painted.
    let notes = Notes {
        regions: vec![Region {
            area: Area::window(10, 10),
            kinds: Kinds::CLICK,
        }],
        ..Notes::default()
    };
    let only_notes = host.encode(&picture(1, VIEWPORT, 1, 1), &notes)?;
    host.write(&only_notes)?;
    ui.until(|ui| {
        let live = ui.screen.front();
        live.is_some_and(|live| live.notes().regions.len() == 1)
    })?;
    next_is_press(&ui, &mut host, 1.0)?;
    let live = ui.screen.front().ok_or("nothing live")?;
    live.painted();
    live.painted();
    assert_eq!(host.next()?, ClientMessage::Ack(1));
    // And new notes under a painted picture need no second painting.
    let only_notes = host.encode(&picture(1, VIEWPORT, 1, 1), &Notes::default())?;
    host.write(&only_notes)?;
    ui.until(|ui| {
        let live = ui.screen.front();
        live.is_some_and(|live| live.notes().regions.is_empty())
    })?;
    ui.screen.front().ok_or("nothing live")?.painted();
    next_is_press(&ui, &mut host, 2.0)?;
    // One frame gives way to the next, which nobody has painted.
    for shade in 2..=3 {
        host.show(&picture(1, VIEWPORT, shade, 1))?;
        ui.until_shade(shade)?;
    }
    next_is_press(&ui, &mut host, 3.0)?;
    ui.screen.front().ok_or("nothing live")?.painted();
    assert_eq!(host.next()?, ClientMessage::Ack(3), "for both of them");
    Ok(())
}

#[test]
fn closing_leaves_nothing_behind() -> Outcome {
    let network = Network::default();
    let (mut ui, hosts) = network.link(quick())?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    let bell = ui.bell.clone();
    let shown = ui.screen.front().ok_or("nothing live")?.clone();
    let start = Instant::now();
    drop(ui);
    let took = start.elapsed();
    assert!(took < Duration::from_millis(500), "it waited for {took:?}");
    assert_eq!(rung(&bell, start + PATIENCE), Some(false));
    // The host sees the end of the stream, after what was sent before.
    let mut rest = Vec::new();
    if let Err(error) = host.stream.read_to_end(&mut rest) {
        assert_eq!(error.kind(), ErrorKind::ConnectionReset);
    }
    assert!(!shown.uplink().is_open());
    assert!(matches!(
        shown.uplink().send(press(1, 1.0)),
        Err(Error::Offline)
    ));
    eventually(|| network.finished.load(Ordering::SeqCst) == 1)?;
    assert_eq!(network.dials.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn closing_while_it_dials_takes_down_what_was_dialled() -> Outcome {
    let hold = Arc::new(Mutex::new(()));
    let held = hold.lock().map_err(|_| "poisoned")?;
    let (dialled, dials) = mpsc::channel();
    let (finished, finishes) = mpsc::channel();
    let gate = hold.clone();
    let dial = move || {
        let _asked = dialled.send(());
        drop(gate.lock());
        let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
        let finished = finished.clone();
        Halves::from_stream(ours, move || {
            let _done = finished.send(theirs);
            None
        })
        .map_err(|_| Fault::Unreachable)
    };
    let link = Link::start(client(), dial, quick())?;
    dials.recv_timeout(PATIENCE)?;
    let start = Instant::now();
    drop(link);
    assert!(start.elapsed() < Duration::from_millis(500));
    drop(held);
    // The connection that came too late says nothing and is taken down.
    let mut theirs = finishes.recv_timeout(PATIENCE)?;
    let mut said = Vec::new();
    theirs.read_to_end(&mut said)?;
    assert!(said.is_empty());
    // The thread is gone and has not dialled again.
    let after = dials.recv_timeout(PATIENCE);
    assert_eq!(after, Err(mpsc::RecvTimeoutError::Disconnected));
    Ok(())
}

#[test]
fn a_pause_ends_the_connection_and_a_return_dials_again() -> Outcome {
    let (mut ui, mut first, hosts) = connected()?;
    first.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    ui.link.pause();
    ui.until(|ui| ui.status == Status::Paused)?;
    assert!(ui.link.uplink().is_none());
    assert!(
        ui.screen.front().is_none(),
        "the old picture takes no input"
    );
    assert_eq!(ui.shades().first().copied(), Some(1));
    // Changes while nobody listens are in the next greeting.
    let turned = Viewport {
        width: 160,
        height: 200,
        scale: 2.0,
    };
    ui.link.resize(turned)?;
    ui.link.set_appearance(false, false);
    assert!(hosts.try_recv().is_err(), "nobody dials during a pause");
    ui.link.resume();
    let mut second = arrival(&hosts)?;
    second.greet()?;
    let hello = second.hello.clone().ok_or("no hello")?;
    assert_eq!(hello.viewport(), Some(turned));
    assert!(matches!(hello, ClientControl::Hello { dark: false, .. }));
    assert_eq!(second.epoch, 2, "a new connection has a new epoch");
    second.show(&picture(1, turned, 2, 1))?;
    ui.until_shade(2)?;
    assert_eq!(ui.news.connection, 2);
    assert!(
        !ui.seen
            .iter()
            .any(|status| matches!(status, Status::Waiting { .. } | Status::Failed(_))),
        "a pause is no fault: {:?}",
        ui.seen
    );
    Ok(())
}

#[test]
fn it_dials_again_after_a_while_and_says_why() -> Outcome {
    let network = Network::failing([Fault::Unreachable, Fault::Unreachable, Fault::Lost]);
    let (mut ui, hosts) = network.link(quick())?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    ui.until(|ui| ui.status == Status::Online)?;
    assert_eq!(network.dials.load(Ordering::SeqCst), 4);
    // What the person could have read; short waits may pass unseen.
    for status in &ui.seen {
        if let Status::Waiting { fault, failed, .. } = status {
            assert!((1..=3).contains(failed));
            assert_eq!(*failed == 3, *fault == Fault::Lost);
        }
    }
    Ok(())
}

#[test]
fn a_fault_that_dialling_cannot_mend_waits_for_the_person() -> Outcome {
    let network = Network::failing([Fault::Untrusted]);
    let (mut ui, hosts) = network.link(quick())?;
    ui.until(|ui| ui.status == Status::Failed(Fault::Untrusted))?;
    assert_eq!(ui.status.to_string(), "The host's key is not trusted.");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(network.dials.load(Ordering::SeqCst), 1);
    ui.link.retry();
    let mut host = arrival(&hosts)?;
    host.greet()?;
    ui.until(|ui| ui.status == Status::Online)
}

#[test]
fn a_person_need_not_wait_for_the_next_attempt() -> Outcome {
    let network = Network::failing([Fault::Unreachable]);
    let slow = Timing {
        first_wait: Duration::from_secs(3600),
        longest_wait: Duration::from_secs(3600),
        ..quick()
    };
    let (mut ui, hosts) = network.link(slow)?;
    ui.until(|ui| matches!(ui.status, Status::Waiting { failed: 1, .. }))?;
    assert!(ui.status.seconds(Instant::now()) > Some(3000));
    ui.link.retry();
    let mut first = arrival(&hosts)?;
    first.greet()?;
    ui.until(|ui| ui.status == Status::Online)?;
    // While it stands, the button does nothing.
    ui.link.retry();
    assert!(ui.link.uplink().is_some());
    // Coming back to the app does not wait either.
    ui.link.pause();
    ui.link.resume();
    let mut second = arrival(&hosts)?;
    second.greet()?;
    ui.until(|ui| ui.status == Status::Online && ui.news.connection == 2)?;
    // Nor does it from the middle of a wait.
    drop(second);
    ui.until(|ui| matches!(ui.status, Status::Waiting { .. }))?;
    ui.link.pause();
    ui.link.resume();
    let mut third = arrival(&hosts)?;
    third.greet()?;
    ui.until(|ui| ui.status == Status::Online && ui.news.connection == 3)
}

#[test]
fn the_transport_knows_best_why_the_host_left() -> Outcome {
    let network = Network::default();
    network.verdict(Fault::NotInstalled);
    let (mut ui, hosts) = network.link(quick())?;
    // The remote shell found no program: the stream ends without a word.
    drop(arrival(&hosts)?);
    ui.until(|ui| ui.status == Status::Failed(Fault::NotInstalled))?;
    assert!(!ui.seen.contains(&Status::Online));
    assert_eq!(network.dials.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn another_version_is_told_and_not_tried_again() -> Outcome {
    for in_hello in [true, false] {
        let (mut ui, hosts) = Network::default().link(quick())?;
        let mut host = arrival(&hosts)?;
        host.control()?;
        let hello = HostControl::Hello {
            version: "2".to_owned(),
            herdr: "9".to_owned(),
            wire: if in_hello { 2 } else { 1 },
        };
        let mut bytes = hello.to_bytes(1)?;
        if !in_hello {
            // The envelope itself, after its length.
            *bytes.get_mut(4).ok_or("short")? = 2;
        }
        host.write(&bytes)?;
        ui.until(|ui| ui.status == Status::Failed(Fault::Version))?;
    }
    Ok(())
}

#[test]
fn events_wait_in_order_and_state_does_not() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    let notify = |at: u32| HostControl::Notify {
        tag: String::new(),
        title: at.to_string(),
        body: String::new(),
    };
    let edge = HostControl::ScrollEdge { win: 1 };
    let cursor = |style: &str| HostControl::Cursor {
        style: style.to_owned(),
    };
    let said = [
        notify(1),
        cursor("Arrow"),
        edge.clone(),
        edge.clone(),
        notify(2),
        HostControl::ClipboardRead { id: 5 },
        edge.clone(),
        cursor("PointingHand"),
        notify(3),
    ];
    for control in &said {
        host.say(control)?;
    }
    ui.until(|ui| {
        ui.events
            .last()
            .is_some_and(|last| last.control == notify(3))
    })?;
    let got: Vec<_> = ui
        .events
        .iter()
        .map(|event| event.control.clone())
        .collect();
    let edges = got.iter().filter(|control| **control == edge).count();
    assert!((2..=3).contains(&edges), "{edges}");
    let rest: Vec<_> = got.into_iter().filter(|control| *control != edge).collect();
    let expected = [
        notify(1),
        notify(2),
        HostControl::ClipboardRead { id: 5 },
        notify(3),
    ];
    assert_eq!(rest, expected);
    assert_eq!(ui.news.cursor.as_deref(), Some("PointingHand"));
    // The answer goes to whoever asked.
    let asked = ui
        .events
        .iter()
        .find(|event| matches!(event.control, HostControl::ClipboardRead { .. }))
        .ok_or("nobody asked")?;
    let answer = ClientControl::Clipboard { id: 5, text: None };
    asked.from.send(answer.clone())?;
    assert_eq!(host.control()?, answer);
    Ok(())
}

#[test]
fn a_goodbye_is_heard_although_nothing_can_be_sent() -> Outcome {
    let network = Network::default();
    let (mut ui, hosts) = network.link(quick())?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    ui.until(|ui| ui.status == Status::Online)?;
    // The reader has to wait for this UI, so it is behind when the host hangs
    // up and the person taps.
    let notify = HostControl::Notify {
        tag: String::new(),
        title: "news".to_owned(),
        body: String::new(),
    };
    for _ in 0..=MAX_WAITING_EVENTS {
        host.say(&notify)?;
    }
    host.say(&HostControl::Error {
        text: "Another client shows the windows now.".to_owned(),
    })?;
    drop(host);
    let uplink = ui.link.uplink().ok_or("no uplink")?;
    eventually(|| uplink.send(press(1, 1.0)).is_err())?;
    assert!(!uplink.is_open());
    ui.until(|ui| ui.status == Status::Failed(Fault::Dismissed))?;
    assert_eq!(network.dials.load(Ordering::SeqCst), 1, "it takes no turns");
    Ok(())
}

#[test]
fn a_host_that_takes_nothing_has_little_time_for_a_reason() -> Outcome {
    let (ours, mut theirs) = UnixStream::pair()?;
    let mut waiting = Some(ours);
    let dial = move || {
        let ours = waiting.take().ok_or(Fault::Unreachable)?;
        let mut halves = Halves::from_stream(ours, || None).map_err(|_| Fault::Lost)?;
        // The reading half still stands and stays silent.
        halves.write = Box::new(Shut);
        Ok(halves)
    };
    let timing = Timing {
        verdict: Duration::from_millis(50),
        first_wait: PATIENCE,
        longest_wait: PATIENCE,
        ..quick()
    };
    let mut ui = Ui::new(Link::start(client(), dial, timing)?);
    let hello = HostControl::Hello {
        version: String::new(),
        herdr: String::new(),
        wire: 1,
    };
    theirs.write_all(&hello.to_bytes(1)?)?;
    let lost = |ui: &Ui| matches!(ui.status, Status::Waiting { fault, .. } if fault == Fault::Lost);
    ui.until(lost)
}

/// A half that has been closed.
struct Shut;

impl Write for Shut {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn questions_of_an_ended_connection_are_dropped() -> Outcome {
    let (mut ui, mut first, hosts) = connected()?;
    ui.until(|ui| ui.status == Status::Online)?;
    let pick = |id| HostControl::Pick {
        id,
        pick: Pick::default(),
    };
    let link = HostControl::OpenUrl {
        url: "https://example.com/".to_owned(),
    };
    for control in [HostControl::ClipboardRead { id: 1 }, link.clone(), pick(7)] {
        first.say(&control)?;
    }
    drop(first);
    // Nobody has looked at any of them yet.
    let mut second = arrival(&hosts)?;
    second.greet()?;
    second.say(&pick(7))?;
    ui.until(|ui| {
        ui.events
            .last()
            .is_some_and(|event| event.control == pick(7))
    })?;
    let heard: Vec<_> = ui
        .events
        .iter()
        .map(|event| event.control.clone())
        .collect();
    assert_eq!(heard, [link, pick(7)]);
    assert!(ui.events.last().is_some_and(|event| event.from.is_open()));
    Ok(())
}

#[test]
fn a_host_that_says_goodbye_is_not_called_again() -> Outcome {
    let network = Network::default();
    let (mut ui, hosts) = network.link(quick())?;
    let mut first = arrival(&hosts)?;
    first.greet()?;
    let error = |text: &str| HostControl::Error {
        text: text.to_owned(),
    };
    // An error in the middle is no goodbye.
    first.say(&error("One message was left out."))?;
    first.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    drop(first);
    let mut second = arrival(&hosts)?;
    second.greet()?;
    second.show(&picture(1, VIEWPORT, 2, 1))?;
    ui.until_shade(2)?;
    second.say(&error("Another client shows the windows now."))?;
    drop(second);
    ui.until(|ui| ui.status == Status::Failed(Fault::Dismissed))?;
    let last = ui.events.last().map(|event| event.control.clone());
    assert_eq!(last, Some(error("Another client shows the windows now.")));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(network.dials.load(Ordering::SeqCst), 2);
    assert_eq!(ui.shades(), [2]);
    // The person takes it back.
    ui.link.retry();
    let mut third = arrival(&hosts)?;
    third.greet()?;
    ui.until(|ui| ui.status == Status::Online)
}

#[test]
fn a_link_needs_a_size_that_exists() {
    let mut wrong = client();
    wrong.viewport.width = 0;
    let dial = || Err(Fault::Unreachable);
    let started = Link::start(wrong, dial, quick());
    assert!(matches!(started, Err(Error::Wire(_))));
}
