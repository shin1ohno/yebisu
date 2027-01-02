//! Waking the UI.

mod support;

use std::time::{Duration, Instant};

use support::{Network, Outcome, PATIENCE, connected, quick, rung};
use yebisu_scene_client::{Fault, Status};
use yebisu_scene_wire::{ClientControl, ClientMessage, HostControl, read_message};

#[test]
fn it_rings_once_for_many_and_stays_silent_for_none() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    ui.until(|ui| ui.news.windows.len() == 1)?;
    for win in [2, 3, 4] {
        host.open(win, false)?;
    }
    ui.until(|ui| ui.news.windows.len() == 4)?;
    // What changes nothing does not ring: an unknown message, an answer that
    // nobody waits for.
    while rung(&ui.bell, Instant::now()).is_some() {}
    host.say(&HostControl::Pong { n: 99 })?;
    host.say(&HostControl::Unknown)?;
    let silence = Instant::now() + Duration::from_millis(50);
    assert_eq!(rung(&ui.bell, silence), None);
    Ok(())
}

/// A window that stands still is not painted again for every answered ping.
#[test]
fn an_answered_ping_wakes_nobody() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    ui.until(|ui| ui.news.windows.len() == 1 && ui.status == Status::Online)?;
    while rung(&ui.bell, Instant::now()).is_some() {}
    let mut answered = 0;
    while answered < 3 {
        let message = read_message(&mut host.stream)?.ok_or("the client left")?;
        if let ClientMessage::Control(ClientControl::Ping { n }) = ClientMessage::read(&message)? {
            host.say(&HostControl::Pong { n })?;
            answered += 1;
        }
    }
    let silence = Instant::now() + Duration::from_millis(50);
    assert_eq!(rung(&ui.bell, silence), None);
    ui.take();
    assert!(ui.news.round_trip.is_some(), "but it is known");
    Ok(())
}

#[test]
fn a_ring_before_anybody_waits_is_not_lost() -> Outcome {
    let (mut ui, _hosts) = Network::failing([Fault::Refused]).link(quick())?;
    // Everything has happened before the first wait.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rung(&ui.bell, Instant::now() + PATIENCE), Some(true));
    ui.take();
    assert_eq!(ui.status, Status::Failed(Fault::Refused));
    let bell = ui.bell.clone();
    drop(ui);
    assert_eq!(rung(&bell, Instant::now() + PATIENCE), Some(false));
    assert_eq!(rung(&bell, Instant::now() + PATIENCE), Some(false));
    Ok(())
}
