//! A terminal that is only looked at: its size is the host's, however small,
//! and nothing done here reaches it.
use super::*;
use crate::core_mock::Host;
use sheprd_client::protocol::{ClientMousePosition, FrameData};

type Outcome = std::result::Result<(), Box<dyn std::error::Error>>;

fn host(size: (u16, u16)) -> Host {
    let host = Host::default();
    host.set_live(&["t1"]);
    host.viewers().size_elsewhere("t1", size);
    host
}

fn watch(host: &Host, history: u32) -> std::result::Result<Observer, Box<dyn std::error::Error>> {
    let (backend, _) = host.recorded(false)?;
    Ok(Observer::attach(
        &backend,
        "t1",
        Size::new(80, 24)?,
        history,
    )?)
}

/// The frame after everything that has arrived.
fn frame(observer: &mut Observer) -> std::result::Result<FrameData, Box<dyn std::error::Error>> {
    let mut screen = crate::core::screen::Screen::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let updates = observer.next(Duration::from_millis(100))?;
        let quiet = updates.is_empty();
        for update in updates {
            screen.apply(update);
        }
        if quiet && let Some(frame) = screen.frame.take() {
            return Ok(frame);
        }
        assert!(Instant::now() < deadline, "a frame");
    }
}

fn text(frame: &FrameData) -> String {
    frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect()
}

fn wheel() -> ClientPaneInputEvent {
    ClientPaneInputEvent::Mouse {
        kind: ClientMouseKind::ScrollUp,
        position: ClientMousePosition::Cell { column: 0, row: 0 },
        geometry: None,
        modifiers: 0,
        lines: 1,
    }
}

/// The peer's first paint has Japanese text, which no single column holds.
#[test]
fn wide_text_in_a_terminal_of_one_column_is_drawn() -> Outcome {
    let host = host((1, 24));
    let mut observer = watch(&host, 0)?;
    let drawn = frame(&mut observer)?;
    assert_eq!((drawn.width, drawn.height), (LEAST, 24));
    host.history()
        .deliver_fixture("t1", "\r\n日本語".as_bytes());
    assert!(text(&frame(&mut observer)?).contains('語'));
    Ok(())
}

/// The computer pulls a pane of Japanese text to one column and back.
#[test]
fn wide_text_survives_a_terminal_that_shrinks_to_one_column() -> Outcome {
    let host = host((80, 24));
    let mut observer = watch(&host, 100)?;
    assert!(text(&frame(&mut observer)?).contains('語'));
    for size in [(1, 24), (80, 24)] {
        host.viewers().size_elsewhere("t1", size);
        observer.follow(Size::new(size.0, size.1)?)?;
        let drawn = frame(&mut observer)?;
        assert_eq!((drawn.width, drawn.height), (size.0.max(LEAST), size.1));
    }
    assert!(host.viewers().resizes().is_empty());
    assert_eq!(host.viewers().size("t1"), Some((80, 24)));
    Ok(())
}

/// A program draws for its new size before anyone here knows that size, so
/// the screen is painted anew, and only then.
#[test]
fn a_new_size_paints_the_screen_anew() -> Outcome {
    let host = host((80, 24));
    let mut observer = watch(&host, 100)?;
    frame(&mut observer)?;
    observer.follow(Size::new(80, 24)?)?;
    assert_eq!(host.viewers().attaches().len(), 1, "the same size");
    host.history()
        .deliver_fixture("t1", b"\x1b[2J\x1b[H\x1b[1;100Hfor the new width");
    assert!(!text(&frame(&mut observer)?).contains("yebisu"));
    host.viewers().size_elsewhere("t1", (120, 40));
    observer.follow(Size::new(120, 40)?)?;
    let drawn = frame(&mut observer)?;
    assert_eq!((drawn.width, drawn.height), (120, 40));
    assert!(text(&drawn).contains("yebisu"), "the host's own paint");
    let attaches = host.viewers().attaches();
    assert_eq!(attaches.len(), 2);
    assert!(attaches.iter().all(|viewer| viewer.observe));
    Ok(())
}

/// A pager reads the wheel as arrow keys and a program that reports the mouse
/// as reports; a shell reads neither.
#[test]
fn a_program_says_whether_a_wheel_turn_is_its_own() -> Outcome {
    let host = host((80, 24));
    let mut observer = watch(&host, 0)?;
    frame(&mut observer)?;
    for (modes, wants) in [
        ("$ ", false),
        ("\x1b[?1049h", true),
        ("\x1b[?1049l", false),
        ("\x1b[?1000h", true),
    ] {
        host.history().deliver_fixture("t1", modes.as_bytes());
        let deadline = Instant::now() + Duration::from_secs(5);
        while observer.wants(&wheel()) != wants {
            observer.next(Duration::from_millis(20))?;
            assert!(Instant::now() < deadline, "{modes:?}");
        }
        assert_eq!(observer.wants(&wheel()), wants, "{modes:?}");
    }
    Ok(())
}

/// A host that paints nothing for the history that was asked is asked again
/// without it, once.
#[test]
fn a_silent_attach_is_made_again_without_history() -> Outcome {
    let host = host((80, 24));
    let mut observer = watch(&host, 100)?;
    frame(&mut observer)?;
    observer.unpainted = Instant::now().checked_sub(SILENT);
    observer.next(Duration::ZERO)?;
    let asked = |host: &Host| {
        let attaches = host.viewers().attaches();
        attaches.iter().map(|v| v.history).collect::<Vec<_>>()
    };
    assert_eq!(asked(&host), [100, 0]);
    frame(&mut observer)?;
    observer.unpainted = Instant::now().checked_sub(SILENT);
    observer.next(Duration::ZERO)?;
    assert_eq!(asked(&host), [100, 0]);
    Ok(())
}
