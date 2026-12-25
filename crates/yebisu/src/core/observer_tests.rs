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

/// A host whose list and attach disagree is asked once for each size it
/// lists, not with every list.
#[test]
fn a_size_the_host_does_not_paint_is_asked_for_once() -> Outcome {
    let host = host((80, 24));
    let mut observer = watch(&host, 0)?;
    let attaches = || host.viewers().attaches().len();
    for _ in 0..3 {
        observer.follow(Size::new(100, 30)?)?;
        assert_eq!(attaches(), 2);
    }
    // The list agrees, and then says the first size again.
    observer.follow(Size::new(80, 24)?)?;
    observer.follow(Size::new(100, 30)?)?;
    assert_eq!(attaches(), 3);
    Ok(())
}

/// Hours of output, then every kind of resize: rotation, keyboard, split.
#[test]
fn issue_2141_a_full_history_survives_every_resize() -> Outcome {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        u16::try_from(seed % u64::from(below)).unwrap_or_default()
    };
    let mut emulator = Emulator::new(held(Size::new(100, 30)?), 1_000);
    let line = |n: usize| format!("{n} 日本語の行 🙂 {}\r\n", "soft wrap ".repeat(n % 14));
    for n in 0..3_000 {
        emulator.feed(line(n).as_bytes());
    }
    assert_eq!(emulator.scroll_metrics().history, 1_000, "a full history");
    for round in 0..400 {
        // One column, with a screen of wide text that has to move, now and then.
        let columns = if round % 17 == 9 { 1 } else { 1 + next(240) };
        let size = Size::new(columns, 1 + next(80))?;
        emulator.resize(held(size));
        emulator.scroll(Scroll::Lines(i32::from(next(200)) - 100));
        if round % 17 == 0 {
            emulator.feed(b"\x1b[?1049h");
        } else if round % 17 == 5 {
            emulator.feed(b"\x1b[?1049l");
        }
        emulator.feed(line(round).as_bytes());
        let frame = emulator.frame();
        frame.validate()?;
        assert_eq!(
            (frame.width, frame.height),
            (size.cols().max(LEAST), size.rows())
        );
        if let Some(cursor) = &frame.cursor {
            assert!(cursor.x < frame.width && cursor.y < frame.height);
        }
    }
    Ok(())
}

/// Pictures in Herdr 2 terminals, Off: the types of before, and nothing else.
#[test]
fn f39_the_setting_decides_what_a_terminal_is_attached_as() -> Outcome {
    let host = host((80, 24));
    let (backend, _) = host.recorded(false)?;
    let id = TerminalId::new("t1")?;
    let switch = Switch::default();
    let size = Size::new(80, 24)?;
    let attach = |role| Attached::attach(&backend, &id, (size, role), &switch);
    for role in [Role::Active, Role::Observer] {
        switch.set(false);
        let attached = attach(role)?;
        let expected = match role {
            Role::Active => matches!(attached, Attached::Own(_)),
            Role::Observer => matches!(attached, Attached::Watched(_)),
        };
        assert!(expected, "{role:?}");
        switch.set(true);
        assert!(matches!(attach(role)?, Attached::Pictures(_)), "{role:?}");
    }
    assert!(Switch::default().on());
    let attaches = host.viewers().attaches();
    let asked = |at: usize| {
        (
            attaches[at].observe,
            attaches[at].size,
            attaches[at].history,
        )
    };
    assert_eq!((asked(0), asked(2)), (asked(1), asked(3)));
    Ok(())
}
