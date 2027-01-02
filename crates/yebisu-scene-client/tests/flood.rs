//! Hosts that send too much, too fast, too broken or too slowly, and hosts
//! that do not read.

mod support;

use std::{
    io::{Read, Write},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use support::{
    Host, Network, Outcome, PATIENCE, VIEWPORT, arrival, connected, connected_with, eventually,
    one_ping, picture, quick,
};
use yebisu_scene_client::{Error, Fault, MAX_WAITING_EVENTS, MAX_WAITING_INPUT, Status, Timing};
use yebisu_scene_wire::{
    Button, ClientControl, ClientMessage, FrameEncoder, HostControl, Mods, Notes, ResyncReason,
    limits::MAX_UNACKNOWLEDGED,
};

/// So many small pictures may be on their way.
const AHEAD: u8 = MAX_UNACKNOWLEDGED as u8;

/// `u32 length, u8 version, u8 type, u16 flags, u32 epoch`, body.
fn envelope(kind: u8, epoch: u32, body: &[u8]) -> Vec<u8> {
    let length = (8 + body.len()) as u32;
    let mut bytes = length.to_le_bytes().to_vec();
    bytes.extend([1, kind, 0, 0]);
    bytes.extend(epoch.to_le_bytes());
    bytes.extend(body);
    bytes
}

fn notify(at: usize) -> HostControl {
    HostControl::Notify {
        tag: String::new(),
        title: at.to_string(),
        body: String::new(),
    }
}

fn press(at: usize) -> ClientControl {
    ClientControl::Press {
        win: 1,
        x: at as f32,
        y: 4.0,
        button: Button::Left,
        clicks: 1,
        mods: Mods::default(),
    }
}

/// Reads until the client asks to start over.
fn wait_resync(host: &mut Host) -> Outcome {
    loop {
        if host.next()? == ClientMessage::Resync(ResyncReason::BadMessage) {
            return Ok(());
        }
    }
}

/// `count` pictures, each made as if every one before had been acknowledged.
fn unasked(epoch: u32, count: u8) -> Outcome<Vec<u8>> {
    let mut encoder = FrameEncoder::new(epoch, VIEWPORT)?;
    let mut bytes = Vec::new();
    for at in 1..=count {
        let scene = picture(1, VIEWPORT, at, 50);
        let encoded = encoder
            .encode(&scene, &Notes::default())?
            .ok_or("the same picture")?;
        encoder.acknowledge(epoch, encoded.frame.ok_or("no frame")?)?;
        bytes.extend(encoded.bytes);
    }
    Ok(bytes)
}

#[test]
fn a_ui_that_sleeps_stops_the_host_and_wakes_to_the_newest_picture() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    ui.until(|ui| ui.news.windows.len() == 1)?;
    for round in 0..20 {
        // As much as the host may send, while the UI does nothing at all.
        for at in 1..=AHEAD {
            host.show(&picture(1, VIEWPORT, round * AHEAD + at, 50))?;
        }
        assert!(!host.encoder.as_ref().is_some_and(FrameEncoder::is_ready));
        host.say(&notify(round.into()))?;
        // Until the reader has everything.
        thread::sleep(Duration::from_millis(5));
        let newest = round * AHEAD + AHEAD;
        ui.until_shade(newest)?;
        // One acknowledgement for all, now that one is painted.
        let id = u32::from(newest);
        while host.next()? != ClientMessage::Ack(id) {}
    }
    println!("taken of {} pictures: {:?}", 20 * AHEAD, ui.taken);
    assert!(ui.taken.is_sorted());
    assert_eq!(ui.news.connection, 1);
    Ok(())
}

#[test]
fn a_window_that_closes_unseen_holds_nothing_up() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    ui.paints = false;
    host.open(2, false)?;
    // All frames that may be on their way are of a window that goes away.
    for at in 1..=AHEAD {
        host.show(&picture(2, VIEWPORT, at, 5))?;
    }
    ui.until_shade(AHEAD)?;
    host.say(&HostControl::Closed { win: 2 })?;
    ui.until(|ui| ui.news.windows.len() == 1)?;
    host.wait_ready()?;
    host.show(&picture(1, VIEWPORT, 99, 5))?;
    ui.until_shade(99)?;
    // The same when the UI has not even taken them.
    host.open(3, false)?;
    host.show(&picture(3, VIEWPORT, 3, 5))?;
    host.say(&HostControl::Closed { win: 3 })?;
    host.wait_ready()
}

#[test]
fn a_host_that_does_not_wait_is_stopped() -> Outcome {
    let (mut ui, mut host, hosts) = connected()?;
    ui.paints = false;
    // Fifty pictures at once where eight are allowed, three times.
    for round in 0..3 {
        host.write(&unasked(host.epoch, 50)?)?;
        if round < 2 {
            wait_resync(&mut host)?;
        }
    }
    let mut next = arrival(&hosts)?;
    next.greet()?;
    ui.until(|ui| ui.news.connection == 2 && ui.status == Status::Online)?;
    assert_eq!(ui.link.uplink().map(|uplink| uplink.connection()), Some(2));
    // No epoch gave more than its first eight pictures.
    println!("pictures taken from the flood: {:?}", ui.taken);
    assert!(ui.taken.iter().all(|at| *at <= AHEAD));
    Ok(())
}

#[test]
fn events_that_nobody_takes_make_the_host_wait() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    let count = MAX_WAITING_EVENTS * 40;
    let mut stream = host.stream.try_clone()?;
    let epoch = host.epoch;
    let writes = thread::spawn(move || -> Outcome {
        for at in 0..count {
            stream.write_all(&notify(at).to_bytes(epoch)?)?;
        }
        Ok(())
    });
    // Nobody takes anything for a while; then all arrive, none lost or twice.
    thread::sleep(Duration::from_millis(100));
    let mut most = 0;
    while ui.events.len() < count {
        let before = ui.events.len();
        ui.until(|ui| ui.events.len() > before)?;
        most = most.max(ui.events.len() - before);
    }
    writes.join().map_err(|_| "the host panicked")??;
    assert!(most <= MAX_WAITING_EVENTS, "{most} at once");
    for (at, event) in ui.events.iter().enumerate() {
        assert_eq!(event.control, notify(at));
    }
    host.show(&picture(1, VIEWPORT, 9, 1))?;
    ui.until_shade(9)
}

#[test]
fn a_reader_that_waits_for_the_ui_still_ends_with_the_link() -> Outcome {
    let network = Network::default();
    let (ui, hosts) = network.link(quick())?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    for at in 0..MAX_WAITING_EVENTS + 10 {
        host.say(&notify(at))?;
    }
    drop(ui);
    eventually(|| network.finished.load(Ordering::SeqCst) == 1)?;
    // Both threads of the client let go of the stream.
    let mut rest = Vec::new();
    let _reset = host.stream.read_to_end(&mut rest);
    Ok(())
}

#[test]
fn broken_messages_are_mended_twice_and_then_the_link_starts_over() -> Outcome {
    let (mut ui, mut host, hosts) = connected()?;
    let broken = |at, epoch| match at {
        0 => envelope(4, epoch, &[1, 2, 3]),             // half a frame
        1 => envelope(9, epoch, &[]),                    // no such type
        _ => envelope(16, epoch, b"{\"t\":\"window\"}"), // a window without an id
    };
    for at in 0..2 {
        host.show(&picture(1, VIEWPORT, 10 + at, 3))?;
        ui.until_shade(10 + at)?;
        host.write(&broken(at, host.epoch))?;
        // What was on its way does not count as broken too.
        for _ in 0..20 {
            let late = envelope(4, host.epoch, &[1]);
            host.write(&late)?;
        }
        let before = host.epoch;
        wait_resync(&mut host)?;
        assert_eq!(host.epoch, before + 1);
        assert_eq!(ui.news.connection, 1);
    }
    host.show(&picture(1, VIEWPORT, 20, 3))?;
    ui.until_shade(20)?;
    host.write(&broken(2, host.epoch))?;
    let mut next = arrival(&hosts)?;
    next.greet()?;
    assert!(next.epoch > host.epoch);
    next.show(&picture(1, VIEWPORT, 30, 3))?;
    ui.until_shade(30)?;
    let kept = ui.shades().first().copied();
    assert_eq!(kept, Some(30));
    Ok(())
}

#[test]
fn an_impossible_length_closes_at_once() -> Outcome {
    for bytes in [
        vec![0xff; 64],
        vec![0, 0, 0, 0, 1, 2, 3],
        b"Welcome to Ubuntu 26.04 LTS\n\n * Documentation".to_vec(),
    ] {
        let network = Network::default();
        let (mut ui, hosts) = network.link(quick())?;
        let mut first = arrival(&hosts)?;
        first.control()?;
        first.write(&bytes)?;
        let mut second = arrival(&hosts)?;
        second.greet()?;
        ui.until(|ui| ui.status == Status::Online)?;
        assert_eq!(second.epoch, 2);
    }
    Ok(())
}

#[test]
fn a_host_that_does_not_read_ends_the_link_when_the_queue_is_full() -> Outcome {
    let (mut ui, mut host, hosts) = connected_with(Timing {
        first_wait: Duration::from_millis(500),
        longest_wait: Duration::from_millis(500),
        ..one_ping()
    })?;
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    assert_eq!(host.next()?, ClientMessage::Ack(1));
    let old = ui.screen.front().ok_or("nothing live")?.clone();
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut sent = 0;
    let error = loop {
        let call = Instant::now();
        let result = old.uplink().send(press(sent));
        slowest = slowest.max(call.elapsed());
        if let Err(error) = result {
            break error;
        }
        sent += 1;
        // Faster than any person, and slow enough for the writer to be heard.
        thread::sleep(Duration::from_micros(20));
        if start.elapsed() > PATIENCE {
            return Err("it never filled".into());
        }
    };
    assert!(matches!(error, Error::Full(MAX_WAITING_INPUT)), "{error}");
    println!("{sent} presses queued or sent; the slowest call took {slowest:?}");
    assert!(sent > MAX_WAITING_INPUT);
    assert!(matches!(old.uplink().send(press(0)), Err(Error::Offline)));
    ui.until(|ui| {
        let fault = Fault::Stuck;
        matches!(ui.status, Status::Waiting { fault: told, .. } if told == fault)
    })?;
    // What the host reads after all is what was sent first, without a gap.
    let mut read = 0;
    while let Ok(control) = host.control() {
        assert_eq!(control, press(read));
        read += 1;
    }
    println!("the host found {read} of them");
    assert!(read > 0 && read <= sent, "{read}");
    let mut next = arrival(&hosts)?;
    next.greet()?;
    ui.until(|ui| ui.news.connection == 2 && ui.status == Status::Online)?;
    // Nothing that was meant for the first host reaches the second.
    ui.link.uplink().ok_or("no uplink")?.send(press(777))?;
    assert_eq!(next.control()?, press(777));
    Ok(())
}

#[test]
fn a_silent_host_is_given_up() -> Outcome {
    let timing = Timing {
        ping: Duration::from_millis(50),
        stalled: Duration::from_millis(60),
        silent: Duration::from_millis(400),
        ..quick()
    };
    let (mut ui, hosts) = Network::default().link(timing)?;
    let mut first = arrival(&hosts)?;
    first.greet()?;
    ui.until(|ui| ui.status == Status::Online)?;
    // It reads no more and says nothing, but its end stays open.
    ui.until(|ui| matches!(ui.status, Status::Stalled { .. }))?;
    assert!(ui.link.uplink().is_some(), "input is still taken");
    let mut second = arrival(&hosts)?;
    second.greet()?;
    ui.until(|ui| ui.news.connection == 2)?;
    Ok(())
}

#[test]
fn a_picture_that_takes_long_is_no_silence() -> Outcome {
    let timing = Timing {
        ping: Duration::from_millis(40),
        stalled: Duration::from_millis(80),
        silent: Duration::from_millis(600),
        ..quick()
    };
    let (mut ui, hosts) = Network::default().link(timing)?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    let bytes = host.encode(&picture(1, VIEWPORT, 5, 2000), &Notes::default())?;
    // Over about 2 s: three times what a silent host is given. No ping is
    // answered meanwhile, because the picture is in the way.
    let steps = 60;
    for part in bytes.chunks(bytes.len().div_ceil(steps)) {
        host.write(part)?;
        thread::sleep(Duration::from_millis(33));
    }
    ui.until_shade(5)?;
    assert_eq!(ui.news.connection, 1, "{:?}", ui.seen);
    Ok(())
}
