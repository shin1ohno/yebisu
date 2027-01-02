//! What happens to a tab of the computer's when its panes change while this
//! iPad looks: no key and no wheel turn is lost or reaches another pane, and
//! the size is taken and given back only when it should be.
use super::*;
use crate::handoff::PublicationGate;
use std::sync::mpsc::{SyncSender, TryRecvError, sync_channel};

const MOUSE: &str = "\x1b[?1000h\x1b[?1006h";

/// Panes one above the other in one tab, `share` parts of the height each.
fn column(panes: &[(&str, f64)]) -> serde_json::Value {
    let blocks = panes
        .iter()
        .map(|(terminal, share)| {
            serde_json::json!({"id": format!("p-{terminal}"), "type": "block",
                "size": {"weight": share}, "content": {"terminal": terminal}})
        })
        .collect::<Vec<_>>();
    serde_json::json!({"spaces": [{"id": "sp1", "name": "Build", "folder": "", "tabs": [
        {"id": "tb1", "name": "job", "root": {"id": "root", "type": "column",
            "children": blocks}}]}]})
}

/// `t1`, `t2` and `t3` in one tab the computer shows, 80 columns wide.
fn three(name: &str) -> Result<Fixture, Box<dyn std::error::Error>> {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3"]);
    host.doc()
        .set_silent(column(&[("t1", 1.0), ("t2", 2.0), ("t3", 3.0)]));
    for (terminal, rows) in [("t1", 10), ("t2", 20), ("t3", 30)] {
        host.viewers().size_elsewhere(terminal, (80, rows));
    }
    Fixture::on(host, name, true, (80, 62))
}

impl Fixture {
    fn focus(&self, index: usize, pane: &str) -> crate::Result<()> {
        self.session.send(Command::Focus(index))?;
        wait("the focus", || self.focused().as_deref() == Some(pane));
        Ok(())
    }

    /// The terminal the next bytes were written to, and those bytes.
    fn typed(&self) -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
        let (channel, bytes) = self.wire.recv_timeout(Duration::from_secs(5))?;
        let mut attaches = self.host.viewers().attaches().into_iter().rev();
        let viewer = attaches
            .find(|viewer| viewer.channel == channel)
            .ok_or("an attached channel")?;
        Ok((viewer.terminal, bytes))
    }

    /// Holds the worker where it reads its commands, until told to go on.
    fn hold(&self) -> Result<SyncSender<()>, Box<dyn std::error::Error>> {
        let (entered, arrived) = sync_channel(1);
        let (go, release) = sync_channel(1);
        let gate = PublicationGate { entered, release };
        self.session.send(Command::PauseInput(gate))?;
        arrived.recv_timeout(Duration::from_secs(5))?;
        Ok(go)
    }

    /// The program of `terminal` prints `text`.
    fn print(&self, terminal: &str, text: &str) {
        self.host
            .history()
            .deliver_fixture(terminal, text.as_bytes());
    }

    fn reads_the_mouse(&self, pane: &str) -> bool {
        self.live().surface.as_ref().is_some_and(|surface| {
            surface
                .panes
                .iter()
                .any(|known| known.pane_id == pane && known.mouse_reporting)
        })
    }

    fn drawn(&self) -> String {
        self.live().surface.as_ref().map_or_else(String::new, |s| {
            s.frame
                .cells
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect()
        })
    }
}

fn wheel() -> ClientPaneInputEvent {
    ClientPaneInputEvent::Mouse {
        kind: ClientMouseKind::ScrollUp,
        position: ClientMousePosition::Cell { column: 3, row: 4 },
        geometry: None,
        modifiers: 0,
        lines: 1,
    }
}

/// A pane before the focused one ends at the moment of the first key: the key
/// goes to the pane it was typed at, not to the one that moved to its place.
#[test]
fn the_first_key_reaches_its_pane_when_another_one_just_ended() -> Outcome {
    let fixture = three("edge-ended")?;
    fixture.focus(1, "t2")?;
    let go = fixture.hold()?;
    fixture.host.doc().end_before_attach("t1");
    fixture.type_text("a")?;
    go.send(())?;
    assert_eq!(fixture.typed()?, ("t2".to_owned(), b"a".to_vec()));
    Ok(())
}

/// The program at the key's own pane ended: the key goes nowhere.
#[test]
fn a_key_for_a_pane_that_just_ended_reaches_no_other() -> Outcome {
    let fixture = three("edge-gone")?;
    fixture.focus(1, "t2")?;
    let go = fixture.hold()?;
    fixture.host.doc().end_before_attach("t2");
    fixture.type_text("a")?;
    go.send(())?;
    wait("the pane is gone", || {
        fixture.focused().is_some_and(|pane| pane != "t2")
    });
    fixture.settle();
    assert_eq!(fixture.wire.try_recv(), Err(TryRecvError::Empty));
    Ok(())
}

/// The pane the mouse was in is closed here: the pane that takes its place is
/// only watched, and gets its own Esc and wheel turns.
#[test]
fn after_a_closed_pane_the_next_one_gets_its_input() -> Outcome {
    let fixture = three("edge-closed")?;
    for terminal in ["t1", "t2"] {
        fixture.host.viewers().set_modes(terminal, MOUSE);
        fixture.print(terminal, MOUSE);
        wait("mouse reporting", || fixture.reads_the_mouse(terminal));
    }
    fixture.input(wheel())?;
    assert_eq!(fixture.typed()?.0, "t1");
    fixture.session.send(Command::ClosePane("t1".into()))?;
    wait("t2 in front", || {
        fixture.focused().as_deref() == Some("t2") && fixture.live().watching
    });
    let (outcomes, answers) = sync_channel(1);
    let agent = yebisu_parity::inbox::AgentKey {
        host: "edge-closed".into(),
        herdr: yebisu_parity::inbox::Herdr::Two,
        pane: "t2".into(),
    };
    // The peer reports the closing kill on the same receiver, as channel 0.
    while fixture.wire.try_recv().is_ok() {}
    fixture.session.send(Command::SendEscape {
        address: "t2".into(),
        reply: escape::Reply::new(agent, outcomes),
    })?;
    assert_eq!(fixture.typed()?, ("t2".to_owned(), b"\x1b".to_vec()));
    answers.recv_timeout(Duration::from_secs(5))?.1?;
    fixture.input(wheel())?;
    let (terminal, bytes) = fixture.typed()?;
    assert_eq!(terminal, "t2");
    assert!(bytes.starts_with(b"\x1b[<64;"), "{bytes:?}");
    Ok(())
}

/// Closing a pane this iPad does not draw is no other screen's doing: the tab
/// stays this iPad's.
#[test]
fn closing_a_hidden_pane_keeps_the_size_this_ipad_took() -> Outcome {
    let fixture = three("edge-hidden")?;
    fixture.focus(2, "t3")?;
    fixture.session.send(Command::TakeSize)?;
    wait("the iPad's size", || !fixture.live().watching);
    fixture.session.send(Command::ToggleZoom)?;
    wait("one pane", || {
        fixture
            .live()
            .surface
            .as_ref()
            .is_some_and(|surface| surface.panes.len() == 1)
    });
    fixture.settle();
    fixture.session.send(Command::ClosePane("t1".into()))?;
    wait("two panes left", || {
        fixture.host.doc().named_terminals() == ["t2", "t3"]
            || fixture.host.viewers().size("t3") == Some(HERE)
    });
    fixture.settle();
    fixture.settle();
    assert!(!fixture.live().watching, "nobody else sized the tab");
    Ok(())
}

/// A cleared screen paints nothing, so its first frame is blank: it is still
/// the frame of the new size, and what comes next is drawn in all of it.
#[test]
fn a_blank_screen_is_drawn_at_the_size_that_was_taken() -> Outcome {
    let host = host()?;
    host.history().enable(0);
    let fixture = Fixture::on(host, "edge-blank", true, THERE)?;
    fixture.type_text("a")?;
    assert_eq!(fixture.typed()?.1, b"a");
    fixture.print("t1", "\x1b[60;1Hlast-line");
    wait("the last line of the iPad's size", || {
        fixture.drawn().contains("last-line")
    });
    Ok(())
}

/// `less` and `man` read a wheel turn as arrow keys without reading the
/// mouse. They get it, at the size they have; a shell's history scrolls here.
#[test]
fn a_wheel_turn_reaches_a_pager_on_a_watched_tab() -> Outcome {
    let fixture = Fixture::new("edge-pager", true)?;
    fixture.input(wheel())?;
    fixture.settle();
    assert!(fixture.attached().is_some_and(|(observe, _)| observe));
    const PAGER: &str = "\x1b[?1049h";
    fixture.host.viewers().set_modes("t1", PAGER);
    fixture.print("t1", &format!("{PAGER}\x1b[Hmanual page"));
    wait("the pager", || fixture.drawn().contains("manual page"));
    fixture.input(wheel())?;
    assert_eq!(fixture.typed()?.1, b"\x1b[A");
    fixture.settle();
    assert!(fixture.live().watching);
    assert_eq!(fixture.host.viewers().size("t1"), Some(THERE));
    assert!(fixture.host.viewers().resizes().is_empty());
    Ok(())
}

/// The computer changes the size just before a wheel turn: the program gets
/// it at the new size, never at the one still drawn here.
#[test]
fn a_wheel_turn_never_brings_an_old_size_back() -> Outcome {
    let fixture = Fixture::new("edge-size", true)?;
    fixture.host.viewers().set_modes("t1", MOUSE);
    fixture.print("t1", MOUSE);
    wait("mouse reporting", || fixture.reads_the_mouse("t1"));
    let go = fixture.hold()?;
    fixture.host.viewers().size_elsewhere("t1", (120, 40));
    fixture.input(wheel())?;
    go.send(())?;
    assert_eq!(fixture.typed()?.0, "t1");
    assert_eq!(fixture.host.viewers().size("t1"), Some((120, 40)));
    wait("the new size", || fixture.frame() == Some((120, 40)));
    Ok(())
}

/// The computer pulls the pane to one column: the tab is still there, and
/// comes back with the pane.
#[test]
fn a_watched_tab_of_one_column_keeps_the_session() -> Outcome {
    let fixture = Fixture::new("edge-narrow", true)?;
    for size in [(1, 24), THERE] {
        fixture.host.viewers().size_elsewhere("t1", size);
        wait("the new size", || {
            fixture.frame() == Some((size.0.max(2), size.1))
        });
        assert!(fixture.live().connected);
    }
    fixture.type_text("a")?;
    assert_eq!(fixture.typed()?, ("t1".to_owned(), b"a".to_vec()));
    Ok(())
}

/// A photo takes a while to reach the host. The computer's window changes
/// meanwhile, and the path is still typed where it was sent.
#[test]
fn a_photo_on_its_way_keeps_the_tab_it_is_for() -> Outcome {
    let host = host()?;
    let probe = Probe::default();
    probe.lock().replies.push_back(None);
    let fixture = Fixture::with(host, "edge-photo", (true, THERE), probe.clone())?;
    let ticket = crate::handoff_ticket::PasteTicket::new(1);
    let (reply, answers) = sync_channel(1);
    let live = fixture.live();
    fixture.session.send(Command::PutImage {
        destination: crate::terminal_input::destination(&live, 1).ok_or("a pane")?,
        ticket,
        upload: crate::core::Upload::image(vec![1, 2, 3]),
        reply,
    })?;
    wait("the photo on its way", || probe.lock().puts.len() == 1);
    // The size that was taken has arrived: the computer's comes after it.
    wait("the iPad's size", || {
        let resizes = fixture.host.viewers().resizes();
        resizes.last().is_some_and(|(_, size)| *size == HERE)
    });
    fixture.host.viewers().size_elsewhere("t1", THERE);
    fixture.settle();
    let put = serde_json::json!({"path": "/state/paste-0.png", "bytes": 3});
    probe.lock().releases.push((0, put));
    answers.recv_timeout(Duration::from_secs(5))?.result?;
    assert_eq!(
        fixture.typed()?,
        ("t1".to_owned(), b"/state/paste-0.png".to_vec())
    );
    // Then the computer gets its size back as ever.
    wait("the computer's size", || fixture.live().watching);
    Ok(())
}

/// The keyboard comes and goes, or the window is dragged: every list is a
/// step behind this iPad's own size. That is no other screen, and the tab
/// stays this iPad's.
#[test]
fn a_window_that_keeps_changing_does_not_give_the_tab_away() -> Outcome {
    let fixture = Fixture::new("edge-drag", true)?;
    fixture.type_text("a")?;
    wait("the iPad's size", || !fixture.live().watching);
    for step in 0..150 {
        let size = Size::new(40 + step % 20, 50)?;
        fixture.session.send(Command::Resize(size))?;
        std::thread::sleep(Duration::from_millis(5));
        assert!(!fixture.live().watching, "given away at step {step}");
    }
    fixture.session.send(Command::Resize(Size::new(61, 50)?))?;
    wait("the last size", || fixture.frame() == Some((61, 50)));
    fixture.settle();
    assert!(!fixture.live().watching);
    assert_eq!(fixture.host.viewers().size("t1"), Some((61, 50)));
    Ok(())
}
