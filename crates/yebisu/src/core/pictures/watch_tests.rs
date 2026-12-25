//! A watched terminal with pictures keeps the rules of `core/observer.rs`.
use super::super::Paint;
use super::*;
use crate::{core::screen::Screen, core_mock::Host};
use sheprd_backend::{Terminal as _, TerminalId};
use std::time::{Duration, Instant};

type Outcome = std::result::Result<(), Box<dyn std::error::Error>>;

fn host(size: (u16, u16)) -> Host {
    let host = Host::default();
    host.viewers().alone();
    host.set_live(&["t1", "box/t7"]);
    host.viewers().size_elsewhere("t1", size);
    host
}

fn open_as(
    host: &Host,
    address: &str,
    role: Role,
) -> std::result::Result<PictureTerminal, Box<dyn std::error::Error>> {
    let (backend, _) = host.recorded(false)?;
    let id = TerminalId::new(address)?;
    Ok(super::super::attach(
        &backend,
        &id,
        Size::new(80, 24)?,
        role,
    )?)
}

/// Reads until `done`, into `screen`.
fn until(
    terminal: &mut PictureTerminal,
    screen: &mut Screen,
    what: &str,
    done: impl Fn(&PictureTerminal, &Screen) -> bool,
) -> Outcome {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(terminal, screen) {
        assert!(Instant::now() < deadline, "{what}: {}", text(screen));
        for update in terminal.next(Duration::from_millis(5))? {
            screen.apply(update);
        }
        if let Some(pictures) = terminal.pictures() {
            screen.pictures = pictures;
        }
    }
    Ok(())
}

fn text(screen: &Screen) -> String {
    let cells = screen.frame.iter().flat_map(|frame| &frame.cells);
    cells.map(|cell| cell.symbol.as_str()).collect()
}

fn painted(terminal: &PictureTerminal, _: &Screen) -> bool {
    matches!(terminal.paint, Paint::Done)
}

fn wide(screen: &Screen) -> Option<(u16, u16)> {
    screen
        .frame
        .as_ref()
        .map(|frame| (frame.width, frame.height))
}

/// The computer pulls a pane of Japanese text with a picture to one column
/// and back: nothing panics, and the picture goes with the paint it was in.
#[test]
fn f39_a_watched_terminal_shrinks_to_one_column_and_is_painted_anew() -> Outcome {
    let host = host((80, 24));
    let paint = "日本語 beside the picture\r\n$ ";
    host.faults().runs("t1", 100, paint);
    let mut watched = open_as(&host, "t1", Role::Observer)?;
    let mut screen = Screen::default();
    until(&mut watched, &mut screen, "the paint", painted)?;
    host.history()
        .deliver_fixture("t1", b"\x1b_Ga=T,f=24,s=1,v=1,c=4,r=2;AAAA\x1b\\");
    until(&mut watched, &mut screen, "the picture", |_, screen| {
        screen.pictures.len() == 1
    })?;
    for size in [(1, 24), (80, 30)] {
        host.viewers().size_elsewhere("t1", size);
        watched.follow(Size::new(size.0, size.1)?)?;
        // Until the new paint the view keeps all it has.
        assert!(watched.pictures().is_none());
        until(&mut watched, &mut screen, "the new size", |_, screen| {
            wide(screen) == Some((size.0.max(observer::LEAST), size.1))
        })?;
        assert!(screen.pictures.is_empty(), "an old picture stayed");
        until(&mut watched, &mut screen, "the whole paint", painted)?;
    }
    assert!(host.viewers().resizes().is_empty());
    let attaches = host.viewers().attaches();
    assert_eq!(attaches.len(), 3);
    assert!(attaches.iter().all(|viewer| viewer.observe));
    // The same size again asks nothing.
    watched.follow(Size::new(80, 30)?)?;
    assert_eq!(host.viewers().attaches().len(), 3);
    Ok(())
}

#[test]
fn f39_a_watched_terminal_says_that_its_pictures_went_with_the_size() -> Outcome {
    let host = host((80, 24));
    host.faults()
        .runs("t1", 100, "watched and then resized\r\n");
    let mut watched = open_as(&host, "t1", Role::Observer)?;
    let mut screen = Screen::default();
    until(&mut watched, &mut screen, "the paint", painted)?;
    assert!(!watched.lacks_pictures());
    host.history()
        .deliver_fixture("t1", b"\x1b_Ga=T,f=24,s=1,v=1,c=4,r=2;AAAA\x1b\\");
    until(&mut watched, &mut screen, "the picture", |_, screen| {
        screen.pictures.len() == 1
    })?;
    host.viewers().size_elsewhere("t1", (100, 30));
    watched.follow(Size::new(100, 30)?)?;
    until(&mut watched, &mut screen, "the new paint", painted)?;
    assert!(watched.lacks_pictures());
    Ok(())
}

/// A host that lists another size than it paints is asked once for each.
#[test]
fn f39_a_watched_size_the_host_does_not_paint_is_asked_for_once() -> Outcome {
    let host = host((80, 24));
    let mut watched = open_as(&host, "t1", Role::Observer)?;
    let attaches = || host.viewers().attaches().len();
    for _ in 0..3 {
        watched.follow(Size::new(100, 30)?)?;
        assert_eq!(attaches(), 2);
    }
    watched.follow(Size::new(80, 24)?)?;
    watched.follow(Size::new(100, 30)?)?;
    assert_eq!(attaches(), 3);
    Ok(())
}

/// Silence is asked about once, and never ends the watching.
#[test]
fn f39_a_silent_watched_terminal_is_asked_again_once_and_stays() -> Outcome {
    let host = host((80, 24));
    let mut watched = open_as(&host, "t1", Role::Observer)?;
    let mut screen = Screen::default();
    until(&mut watched, &mut screen, "the paint", painted)?;
    let silence = || Paint::Waiting {
        deadline: Instant::now(),
        retry: false,
    };
    // Refused, the attachment that is there stays.
    host.viewers().refuse_observers(true);
    watched.paint = silence();
    assert!(watched.next(Duration::ZERO)?.is_empty());
    assert!(
        !host
            .viewers()
            .detached(host.viewers().attaches()[0].channel)
    );
    host.viewers().refuse_observers(false);
    watched.replays = true;
    watched.paint = silence();
    assert!(watched.next(Duration::ZERO)?.is_empty());
    let asked = || {
        let attaches = host.viewers().attaches();
        attaches.iter().map(|v| v.history).collect::<Vec<_>>()
    };
    assert_eq!(asked(), [10_000, 0]);
    until(&mut watched, &mut screen, "the second paint", painted)?;
    watched.paint = silence();
    assert!(watched.next(Duration::ZERO)?.is_empty());
    assert_eq!(asked(), [10_000, 0]);
    Ok(())
}

/// The reply to an attach on another machine names the terminal as that
/// machine does. A second attach goes to the same terminal all the same.
#[test]
fn f39_a_second_attach_stays_on_the_other_machine() -> Outcome {
    for role in [Role::Active, Role::Observer] {
        let host = host((80, 24));
        host.set_live(&["t7", "box/t7"]);
        host.viewers()
            .describe("box/t7", serde_json::json!({"address": "t7"}));
        let mut terminal = open_as(&host, "box/t7", role)?;
        let mut screen = Screen::default();
        until(&mut terminal, &mut screen, "the paint", painted)?;
        terminal.paint = Paint::Waiting {
            deadline: Instant::now(),
            retry: false,
        };
        terminal.next(Duration::ZERO)?;
        let attaches = host.viewers().attaches();
        let names: Vec<_> = attaches.iter().map(|v| v.terminal.as_str()).collect();
        assert_eq!(names, ["box/t7", "box/t7"], "{role:?}");
    }
    Ok(())
}
