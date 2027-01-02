//! The link breaks, the program is missing, the app leaves the screen, the host
//! asks something.
use super::{
    stage::{NO_MODS, Stage, app, at, network},
    support::{self, Outcome},
};
use crate::{
    question::CALM,
    remote_scene::{Around, Dial, RemoteSurface, SurfaceEvent, dial::fault_of},
    shell::style::tint,
};
use gpui::{ClipboardItem, CursorStyle};
use herdr_ssh::TunnelExit;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::sleep,
    time::Duration,
};
use yebisu_scene_client::{Fault, Halves, Status};
use yebisu_scene_wire::{ClientControl, HostControl, Notes};

/// Everything the surface asked of the app.
fn asked(stage: &mut Stage) -> Rc<RefCell<Vec<SurfaceEvent>>> {
    let events: Rc<RefCell<Vec<SurfaceEvent>>> = Rc::default();
    let (kept, surface) = (events.clone(), stage.surface.clone());
    stage.cx.update(|_, cx| {
        cx.subscribe(&surface, move |_, event: &SurfaceEvent, _| {
            kept.borrow_mut().push(event.clone());
        })
        .detach();
    });
    events
}

fn words(stage: &mut Stage) -> Option<String> {
    stage.read(|this| this.trouble().map(|(words, _)| words.to_string()))
}

fn dimmed(stage: &mut Stage) -> bool {
    let scrim = gpui::Hsla::from(tint::POPOVER_SCRIM);
    let quads = stage.cx.update(|window, _| window.painted_quads());
    quads
        .iter()
        .any(|quad| quad.background.as_solid() == Some(scrim))
}

/// The bar says whose window this is, whatever title the host gives it.
#[test]
fn no_title_pushes_the_name_of_the_host_out_of_the_bar() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let name = stage.cx.debug_bounds("remote-host").ok_or("no name")?;
    for title in ["", "Terminal", &"Terminal · another host ".repeat(40)] {
        let title = title.to_owned();
        let named = HostControl::Window {
            win: 1,
            title: title.clone(),
            main: true,
        };
        stage.host.say(&named)?;
        stage.until("the title", |this| this.screen.title() == Some(&title))?;
        stage.cx.run_until_parked();
        assert_eq!(stage.cx.debug_bounds("remote-host"), Some(name), "{title}");
        let words = stage.cx.debug_bounds("remote-title").ok_or("no title")?;
        assert!(words.left() > name.right());
    }
    Ok(())
}

#[test]
fn a_lost_link_keeps_the_picture_and_comes_back() -> Outcome {
    let mut app = app();
    let around = Around {
        hardware_keyboard: true,
        ..Around::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    assert!(!dimmed(&mut stage));
    assert_eq!(words(&mut stage), None);
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    assert!(dimmed(&mut stage));
    let left = stage.read(|this| this.screen.layers().len());
    assert_eq!(left, 1, "the last picture stays");
    assert!(words(&mut stage).is_some());
    // Nobody hears what is done to a memory.
    stage.tap(10.0, 10.0);

    let mut host = support::arrival(&stage.hosts)?;
    host.greet()?;
    assert!(host.epoch > stage.host.epoch, "ids never mean two things");
    stage.host = host;
    stage.show(1, 7, Notes::default())?;
    assert!(!dimmed(&mut stage));
    assert_eq!(words(&mut stage), None);
    stage.silence()?;
    stage.tap(10.0, 10.0);
    assert!(matches!(stage.said()?, ClientControl::Press { .. }));
    Ok(())
}

/// Fails with these, one after the other, and connects then.
fn failing(faults: Vec<Fault>) -> (Dial, mpsc::Receiver<std::os::unix::net::UnixStream>) {
    let (mut dial, hosts) = network();
    let faults = Arc::new(Mutex::new(VecDeque::from(faults)));
    let dial = move || -> Result<Halves, Fault> {
        let fault = faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        fault.map_or_else(&mut dial, Err)
    };
    (Box::new(dial), hosts)
}

#[test]
fn a_host_without_the_program_says_so_and_waits_for_the_person() -> Outcome {
    // What the shell of the host answers, through the real classes.
    let exit = TunnelExit::Remote {
        exit_status: Some(127),
        stderr_tail: Vec::new(),
    };
    let missing = fault_of(&exit).ok_or("no fault")?;
    let (dial, hosts) = failing(vec![missing]);
    let mut app = app();
    app.executor().allow_parking();
    let (surface, cx) =
        app.add_window_view(|_, cx| RemoteSurface::new("a host", dial, support::quick(), cx));
    let end = std::time::Instant::now() + support::PATIENCE;
    while surface.read_with(cx, |this, _| this.status) != Status::Failed(Fault::NotInstalled) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < end);
        sleep(Duration::from_millis(1));
    }
    let trouble = surface.read_with(cx, |this, _| this.trouble());
    let (words, again) = trouble.ok_or("nothing is said")?;
    assert_eq!(words, "yebisu-modhost is not installed on this host.");
    assert!(
        again && hosts.try_recv().is_err(),
        "it does not try by itself"
    );
    for name in [
        "remote-bar",
        "remote-close",
        "remote-notice",
        "remote-retry",
    ] {
        assert!(cx.debug_bounds(name).is_some(), "{name}");
    }
    // The person has installed it.
    let retry = cx.debug_bounds("remote-retry").ok_or("no button")?.center();
    cx.simulate_click(retry, gpui::Modifiers::default());
    let mut host = support::arrival(&hosts)?;
    host.greet()?;
    Ok(())
}

#[test]
fn the_way_back_is_there_whatever_the_host_does() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let events = asked(&mut stage);
    for shut in [false, true] {
        if shut {
            stage.host.stream.shutdown(std::net::Shutdown::Both)?;
            stage.until("the loss", |this| !this.screen.is_live())?;
        }
        let close = stage.cx.debug_bounds("remote-close").ok_or("no way back")?;
        assert!(close.size.height >= gpui::px(44.0));
        stage
            .cx
            .simulate_click(close.center(), gpui::Modifiers::default());
        assert_eq!(events.borrow_mut().pop(), Some(SurfaceEvent::Close));
    }
    Ok(())
}

#[test]
fn off_the_screen_the_host_knows_that_nobody_looks() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.act(|this, _, cx| this.leave_screen(true, cx));
    assert_eq!(stage.said()?, ClientControl::Visible { win: 1, on: false });
    stage.act(|this, _, cx| this.return_to_screen(cx));
    assert_eq!(stage.said()?, ClientControl::Visible { win: 1, on: true });
    // Coming to the front again without having been away says nothing.
    stage.act(|this, _, cx| this.return_to_screen(cx));
    stage.silence()?;

    // Another window comes to the front meanwhile, and goes again. The host is
    // told once about all of them.
    stage.act(|this, _, cx| this.leave_screen(true, cx));
    assert!(matches!(
        stage.said()?,
        ClientControl::Visible { on: false, .. }
    ));
    stage.host.open(2, true)?;
    stage.show(2, 2, Notes::default())?;
    stage.host.say(&HostControl::Closed { win: 1 })?;
    stage.host.say(&HostControl::Closed { win: 2 })?;
    stage.host.open(3, true)?;
    stage.until("the last one", |this| {
        !this.screen.is_live() && this.screen.windows().len() == 1
    })?;
    // It has no picture, and would get none if the host went on thinking so.
    stage.act(|this, _, cx| this.return_to_screen(cx));
    assert_eq!(stage.said()?, ClientControl::Visible { win: 3, on: true });
    stage.silence()?;
    stage.show(3, 4, Notes::default())?;

    // For longer: the link ends, and a new one starts on the return.
    stage.act(|this, _, cx| this.leave_screen(false, cx));
    stage.until("the pause", |this| this.status == Status::Paused)?;
    assert!(dimmed(&mut stage));
    assert!(stage.hosts.try_recv().is_err());
    stage.act(|this, _, cx| this.return_to_screen(cx));
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    stage.show(1, 5, Notes::default())
}

/// Asks, and gives the person the time to read it.
fn ask(stage: &mut Stage, control: HostControl) -> Outcome {
    stage.host.say(&control)?;
    stage.until("the question", |this| this.gate.is_open())?;
    stage.wait(CALM);
    Ok(())
}

fn click(stage: &mut Stage, name: &'static str) -> Outcome {
    let at = stage.cx.debug_bounds(name).ok_or(name)?.center();
    stage.cx.simulate_click(at, gpui::Modifiers::default());
    Ok(())
}

#[test]
fn the_clipboard_is_read_only_with_leave() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage
        .cx
        .write_to_clipboard(ClipboardItem::new_string("secret".to_owned()));
    ask(&mut stage, HostControl::ClipboardRead { id: 4 })?;
    // The picture takes nothing while the question is open.
    stage.tap(10.0, 10.0);
    stage.silence()?;
    click(&mut stage, "remote-answer-no")?;
    let refused = ClientControl::Clipboard { id: 4, text: None };
    assert_eq!(stage.said()?, refused);
    ask(&mut stage, HostControl::ClipboardRead { id: 5 })?;
    click(&mut stage, "remote-answer-yes")?;
    let text = Some("secret".to_owned());
    assert_eq!(stage.said()?, ClientControl::Clipboard { id: 5, text });
    // More questions than a person can read are refused.
    for id in 10..15 {
        stage.host.say(&HostControl::ClipboardRead { id })?;
    }
    stage.host.say(&HostControl::Cursor {
        style: "Crosshair".to_owned(),
    })?;
    stage.until("all of them", |this| this.cursor == CursorStyle::Crosshair)?;
    assert_eq!(
        stage.said()?,
        ClientControl::Clipboard { id: 14, text: None }
    );
    // What the host copies comes along.
    let text = "from the host".to_owned();
    stage.host.say(&HostControl::ClipboardWrite { text })?;
    stage.host.say(&HostControl::Cursor {
        style: "IBeam".to_owned(),
    })?;
    stage.until("the copy", |this| this.cursor == CursorStyle::IBeam)?;
    let copied = stage.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("from the host"));
    Ok(())
}

#[test]
fn a_question_of_a_lost_link_goes_away() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    ask(&mut stage, HostControl::ClipboardRead { id: 4 })?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    assert!(stage.read(|this| !this.notice.asks()));
    Ok(())
}

#[test]
fn links_are_shown_first_and_only_https() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let events = asked(&mut stage);
    let open = |url: &str| HostControl::OpenUrl {
        url: url.to_owned(),
    };
    for url in [
        "http://example.com",
        "file:///etc/passwd",
        "https://",
        "https://a b",
    ] {
        stage.host.say(&open(url))?;
    }
    ask(&mut stage, open("https://example.com/a"))?;
    assert_eq!(events.borrow().len(), 4, "the others are only named");
    stage.cx.simulate_keystrokes("escape");
    assert!(stage.cx.cx.opened_url().is_none());
    ask(&mut stage, open("https://example.com/b"))?;
    click(&mut stage, "remote-answer-yes")?;
    let opened = stage.cx.cx.opened_url();
    assert_eq!(opened.as_deref(), Some("https://example.com/b"));
    // The key did not go to the host.
    stage.silence()
}

#[test]
fn a_notification_of_the_host_is_said_as_its_words() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let events = asked(&mut stage);
    stage.host.say(&HostControl::Notify {
        tag: "t".to_owned(),
        title: "Build\u{7}".to_owned(),
        body: "done".to_owned(),
    })?;
    let end = std::time::Instant::now() + support::PATIENCE;
    while events.borrow().is_empty() && std::time::Instant::now() < end {
        stage.cx.run_until_parked();
        sleep(Duration::from_millis(1));
    }
    let notify = SurfaceEvent::Notify {
        words: "a host: Build: done".to_owned(),
        tag: "t".to_owned(),
    };
    assert_eq!(events.borrow().last(), Some(&notify));
    Ok(())
}

#[test]
fn the_words_of_a_host_that_ends_are_shown() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let text = "Another device has the windows now.\u{1b}[31m".to_owned();
    stage.host.say(&HostControl::Error { text })?;
    stage.host.stream.shutdown(std::net::Shutdown::Write)?;
    let ended = Status::Failed(Fault::Dismissed);
    stage.until("the end", |this| this.status == ended)?;
    let said = stage.read(|this| this.notice.said.clone());
    assert_eq!(
        said.as_deref(),
        Some("Another device has the windows now. [31m")
    );
    assert_eq!(
        words(&mut stage).as_deref(),
        Some("The host ended this connection.")
    );
    Ok(())
}

/// The host's window starts again. A client that has just come gets the last picture
/// of the one before, and then hears that this window is closed: so the picture
/// stays and does not look live, and the next link is dialled without a tap.
#[test]
fn a_picture_of_a_closed_window_stays_dimmed_until_the_next_link() -> Outcome {
    let mut app = app();
    let around = Around {
        hardware_keyboard: true,
        ..Around::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    stage.show(1, 7, Notes::default())?;
    assert!(!dimmed(&mut stage));
    stage.host.say(&HostControl::Closed { win: 1 })?;
    stage.until("the end of the window", |this| !this.screen.is_live())?;
    assert!(dimmed(&mut stage));
    assert_eq!(stage.read(|this| this.screen.layers().len()), 1);
    let last = "The host has no window now. This is its last picture.";
    assert_eq!(words(&mut stage).as_deref(), Some(last));
    // Nobody hears what is done to it.
    stage.tap(10.0, 10.0);

    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    stage.show(1, 8, Notes::default())?;
    assert!(!dimmed(&mut stage));
    assert_eq!(words(&mut stage), None);
    stage.silence()
}

/// The host's window ended too often: the link stays open for other things, and
/// no picture comes until a new client does.
#[test]
fn a_window_that_has_stopped_says_so_and_can_be_started_again() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let stop = |stage: &mut Stage| -> Outcome {
        let text = "Herdr's window ended five times.".to_owned();
        stage.host.say(&HostControl::Error { text })?;
        stage.until("the words", |this| this.notice.said.is_some())
    };
    stop(&mut stage)?;
    let stopped = Some("The host's window has stopped.".to_owned());
    assert_eq!(words(&mut stage), stopped);
    assert!(dimmed(&mut stage), "it is no picture of now");
    assert_eq!(stage.read(|this| this.status), Status::Online);
    // It goes on by itself.
    stage.show(1, 2, Notes::default())?;
    assert_eq!(words(&mut stage), None);
    assert!(!dimmed(&mut stage));

    stop(&mut stage)?;
    let connection = |this: &RemoteSurface| Some(this.link.as_ref()?.uplink()?.connection());
    let before = stage.read(connection);
    assert!(before.is_some());
    click(&mut stage, "remote-retry")?;
    // At once, not when the silent host is given up.
    assert_ne!(stage.read(connection), before);
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    stage.show(1, 3, Notes::default())?;
    assert_eq!(words(&mut stage), None);
    assert!(!dimmed(&mut stage));
    Ok(())
}

/// A window that is given up is closed first, and then the host says why. The
/// link stays open and nothing dials by itself, so the person gets the button.
#[test]
fn a_window_that_was_closed_and_is_given_up_can_be_started_again() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let give_up = |stage: &mut Stage| -> Outcome {
        let text = "Herdr's window ended five times.".to_owned();
        stage.host.say(&HostControl::Error { text })?;
        stage.until("the words", |this| this.notice.said.is_some())?;
        assert!(!stage.read(|this| this.screen.is_live()));
        assert!(stage.read(|this| this.status.is_connected()));
        stage.cx.run_until_parked();
        assert!(stage.cx.debug_bounds("remote-retry").is_some(), "no button");
        let stopped = Some("The host's window has stopped.".to_owned());
        assert_eq!(words(stage), stopped);
        click(stage, "remote-retry")?;
        stage.host = support::arrival(&stage.hosts)?;
        stage.host.greet()?;
        stage.until("the next link", |this| this.notice.said.is_none())
    };
    stage.host.say(&HostControl::Closed { win: 1 })?;
    stage.until("the end of the window", |this| !this.screen.is_live())?;
    // Alone this is a window that starts again: the host ends the link for it.
    assert!(stage.cx.debug_bounds("remote-retry").is_none());
    give_up(&mut stage)?;
    // The next link gets no window at all before the host gives up.
    give_up(&mut stage)?;
    stage.show(1, 2, Notes::default())?;
    assert_eq!(words(&mut stage), None);
    assert!(!dimmed(&mut stage));
    Ok(())
}

/// The iPad may see the end of a link and the next one at once.
#[test]
fn words_of_a_link_that_has_ended_are_not_shown_over_the_next() -> Outcome {
    let mut app = app();
    let mut stage = Stage::with(&mut app, Around::default(), support::quick())?;
    for (next, is_heard) in [(2, false), (3, true)] {
        let text = "The window starts again.".to_owned();
        stage.host.say(&HostControl::Error { text })?;
        if is_heard {
            stage.until("the words", |this| this.notice.said.is_some())?;
        }
        // So it was not the last word, and the link dials by itself.
        stage.host.open(1, true)?;
        stage.host.stream.shutdown(std::net::Shutdown::Write)?;
        stage.host = support::arrival(&stage.hosts)?;
        stage.host.greet()?;
        sleep(Duration::from_millis(100));
        stage.until("the next link", |this| {
            this.screen.connection() == next && this.status.is_connected()
        })?;
        let said = stage.read(|this| this.notice.said.clone());
        assert_eq!(said, None, "{is_heard}");
    }
    Ok(())
}

/// A window that closes gives everything back.
#[test]
fn closing_ends_the_link_and_the_textures() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage
        .cx
        .simulate_mouse_move(at(5.0, 5.0), None, gpui::Modifiers::default());
    let moved = ClientControl::Move {
        win: 1,
        x: 5.0,
        y: 5.0,
        button: None,
        mods: NO_MODS,
    };
    assert_eq!(stage.said()?, moved);
    stage.act(|this, window, cx| this.close(window, cx));
    // The stream ends; whatever was said before it is no input.
    let end = loop {
        match stage.host.next() {
            Ok(_) => {}
            Err(error) => break error.to_string(),
        }
    };
    assert_eq!(end, "the client left");
    assert_eq!(
        stage.read(|this| (this.store.len(), this.link.is_none())),
        (0, true)
    );
    Ok(())
}

/// A window too small for a picture asks no host for one, and says why.
#[test]
fn without_room_nobody_is_dialled() -> Outcome {
    let (dial, hosts) = network();
    let mut app = app();
    app.executor().allow_parking();
    let mut held = None;
    let (surface, cx) = app.add_window_view(|_, cx| {
        let mut surface = RemoteSurface::new("a host", dial, support::quick(), cx);
        held = surface.dial.take();
        surface
    });
    cx.simulate_resize(gpui::size(gpui::px(100.0), gpui::px(700.0)));
    surface.update(cx, |this, cx| {
        this.fit = None;
        this.dial = held;
        cx.notify();
    });
    cx.run_until_parked();
    let trouble = surface.read_with(cx, |this, _| this.trouble());
    assert!(trouble.is_some_and(|(words, again)| words.contains("no room") && !again));
    assert!(hosts.try_recv().is_err());
    cx.simulate_resize(gpui::size(gpui::px(900.0), gpui::px(700.0)));
    support::arrival(&hosts)?;
    Ok(())
}
