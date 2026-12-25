//! Hosts that come and go in the middle of things.

mod support;

use std::sync::atomic::Ordering;

use support::{
    Network, Outcome, VIEWPORT, arrival, connected, connected_with, eventually, one_ping, picture,
    quick, shade,
};
use yebisu_scene_client::{Error, Status};
use yebisu_scene_wire::{ClientControl, ClientMessage, HostControl, Notes, Viewport};

#[test]
fn the_stream_may_end_at_any_byte() -> Outcome {
    let network = Network::default();
    let (mut ui, hosts) = network.link(quick())?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    host.show(&picture(1, VIEWPORT, 1, 40))?;
    ui.until_shade(1)?;
    let whole = host.encode(&picture(1, VIEWPORT, 99, 40), &Notes::default())?;
    // Every cut of the first bytes, where the envelope is, and some later ones.
    let cuts = (0..16).chain((16..whole.len()).step_by(whole.len() / 24 + 1));
    let mut connections = 1;
    for cut in cuts {
        let scene = picture(1, VIEWPORT, 99, 40);
        let part = host.encode(&scene, &Notes::default());
        let part = part.unwrap_or_else(|_| whole.clone());
        host.write(part.get(..cut).ok_or("cut")?)?;
        drop(host);
        // The last whole picture stays, and takes no input.
        ui.until(|ui| ui.screen.front().is_none())?;
        assert_eq!(ui.shades().first().copied(), Some(1));
        host = arrival(&hosts)?;
        host.greet()?;
        connections += 1;
        assert_eq!(host.epoch, connections, "each connection has its epoch");
        host.show(&picture(1, VIEWPORT, 1, 40))?;
        ui.until_shade(1)?;
        assert_eq!(ui.news.connection, u64::from(connections));
        assert_eq!(ui.news.windows.len(), 1, "windows are not counted twice");
    }
    println!("{connections} connections");
    assert!(!ui.taken.contains(&99), "half a picture was shown");
    Ok(())
}

#[test]
fn input_on_an_old_picture_never_reaches_a_new_host() -> Outcome {
    let (mut ui, mut first, hosts) = connected()?;
    first.show(&picture(1, VIEWPORT, 1, 1))?;
    first.say(&HostControl::ClipboardRead { id: 1 })?;
    ui.paints = false;
    ui.until(|ui| ui.shade() == Some(1) && !ui.events.is_empty())?;
    let old = ui.screen.front().ok_or("nothing live")?.clone();
    let question = ui.events.pop().ok_or("no question")?;
    drop(first);
    let mut second = arrival(&hosts)?;
    second.greet()?;
    second.say(&HostControl::ClipboardRead { id: 1 })?;
    ui.until(|ui| ui.news.connection == 2 && !ui.events.is_empty())?;
    // The person looks at the old picture and at the old question.
    let answer = ClientControl::Clipboard {
        id: 1,
        text: Some("secret".to_owned()),
    };
    assert!(matches!(question.from.send(answer), Err(Error::Offline)));
    let leave = ClientControl::Leave { win: 1 };
    assert!(matches!(
        old.uplink().send(leave.clone()),
        Err(Error::Offline)
    ));
    old.painted();
    drop(old);
    // The first thing the new host hears was meant for it.
    second.show(&picture(1, VIEWPORT, 2, 1))?;
    ui.until_shade(2)?;
    let live = ui.screen.front().ok_or("nothing live")?;
    live.uplink().send(leave.clone())?;
    assert_eq!(second.next()?, ClientMessage::Control(leave));
    live.painted();
    assert_eq!(second.next()?, ClientMessage::Ack(1));
    Ok(())
}

#[test]
fn a_new_size_in_the_middle_of_a_picture() -> Outcome {
    let (mut ui, mut host, _hosts) = connected_with(one_ping())?;
    host.show(&picture(1, VIEWPORT, 1, 500))?;
    ui.until_shade(1)?;
    // The ping came before this.
    assert_eq!(host.next()?, ClientMessage::Ack(1));
    let bytes = host.encode(&picture(1, VIEWPORT, 2, 500), &Notes::default())?;
    let (start, end) = bytes.split_at(bytes.len() / 2);
    host.write(start)?;
    let mut size = VIEWPORT;
    for width in [210, 220, 230] {
        size = Viewport { width, ..VIEWPORT };
        ui.link.resize(size)?;
    }
    while host.control()?.viewport() != Some(size) {}
    // The rest of the old picture, and a whole new one behind it.
    host.write(end)?;
    host.show(&picture(1, size, 3, 500))?;
    ui.until_shade(3)?;
    assert!(
        !ui.taken.contains(&2),
        "a picture of the old size came late"
    );
    assert_eq!(ui.news.connection, 1);
    assert_eq!(ui.status, Status::Online);
    Ok(())
}

#[test]
fn many_restarts_leave_one_connection() -> Outcome {
    let network = Network::default();
    let (mut ui, hosts) = network.link(quick())?;
    for at in 1..=30 {
        let mut host = arrival(&hosts)?;
        host.greet()?;
        host.show(&picture(1, VIEWPORT, at, 1))?;
        ui.until_shade(at)?;
        if at % 3 == 0 {
            ui.link.pause();
            ui.link.resume();
        }
    }
    let mut last = arrival(&hosts)?;
    last.greet()?;
    ui.until(|ui| ui.news.connection == 31 && ui.status == Status::Online)?;
    eventually(|| network.finished.load(Ordering::SeqCst) == 30)?;
    assert_eq!(network.dials.load(Ordering::SeqCst), 31);
    Ok(())
}
