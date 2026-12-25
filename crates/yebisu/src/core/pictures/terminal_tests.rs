//! The attachment itself, against the private core peer.
use super::*;
use crate::core_mock::Host;
use sheprd_backend::Terminal as _;
use std::sync::mpsc::Receiver;

const QUERY: &[u8] = b"\x1b_Ga=q,i=31,f=24,s=1,v=1;AAAA\x1b\\";
const PICTURE: &[u8] = b"\x1b[8;3H\x1b_Ga=T,f=24,s=1,v=1,c=2,r=1;AAAA\x1b\\";

fn open(host: &Host) -> (CoreBackend, Receiver<(u32, Vec<u8>)>) {
    host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"))
}

fn attached(backend: &CoreBackend, role: Role) -> PictureTerminal {
    attached_to(backend, "t1", role)
}

fn attached_to(backend: &CoreBackend, address: &str, role: Role) -> PictureTerminal {
    let id = TerminalId::new(address).unwrap_or_else(|e| panic!("id: {e}"));
    let size = Size::new(40, 12).unwrap_or_else(|e| panic!("size: {e}"));
    attach(backend, &id, size, role).unwrap_or_else(|e| panic!("attach: {e}"))
}

/// Reads `terminals` until `done`, at most for a while.
fn until(
    what: &str,
    terminals: &mut [&mut PictureTerminal],
    mut done: impl FnMut(&[&mut PictureTerminal]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(terminals) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        for terminal in terminals.iter_mut() {
            terminal
                .next(Duration::from_millis(5))
                .unwrap_or_else(|e| panic!("next: {e}"));
        }
    }
}

fn painted(terminal: &PictureTerminal) -> bool {
    matches!(terminal.paint, Paint::Done)
}

fn row(terminal: &PictureTerminal, text: &str) -> bool {
    let frame = terminal.emulator.frame();
    let all: String = frame.cells.iter().map(|c| c.symbol.as_str()).collect();
    all.contains(text)
}

#[test]
fn f39_only_the_viewer_that_types_answers_once_and_only_after_the_first_paint() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, wire) = open(&host);
    let mut active = attached(&backend, Role::Active);
    let mut watcher = attached(&backend, Role::Observer);
    // Behind the attach at once: part of the first paint, as far as anyone
    // can tell.
    host.history().deliver_fixture("t1", QUERY);
    host.history().deliver_fixture("t1", PICTURE);
    until(
        "the first paints",
        &mut [&mut active, &mut watcher],
        |all| all.iter().all(|terminal| painted(terminal)),
    );
    assert!(wire.try_recv().is_err(), "the first paint was answered");
    // Both draw the picture.
    until("the picture", &mut [&mut active, &mut watcher], |all| {
        all.iter().all(|terminal| terminal.shown.len() == 1)
    });
    assert_eq!((active.shown[0].left, active.shown[0].top), (2., 7.));
    assert_eq!((watcher.shown[0].left, watcher.shown[0].top), (2., 7.));

    host.history().deliver_fixture("t1", QUERY);
    host.history().deliver_fixture("t1", b"MARK");
    let mut answers = Vec::new();
    until("the answer", &mut [&mut active, &mut watcher], |all| {
        answers.extend(wire.try_iter());
        !answers.is_empty() && all.iter().all(|terminal| row(terminal, "MARK"))
    });
    // The peer prints the answer again; that is not a new question.
    let quiet = Instant::now() + Duration::from_millis(300);
    until("the rest", &mut [&mut active, &mut watcher], |_| {
        answers.extend(wire.try_iter());
        Instant::now() > quiet
    });
    let texts: Vec<_> = answers.iter().map(|(_, bytes)| bytes.as_slice()).collect();
    assert_eq!(texts, [b"\x1b_Gi=31;OK\x1b\\"]);
    let attaches = host.viewers().attaches();
    let types = attaches.iter().find(|attached| !attached.observe);
    assert_eq!(types.map(|attached| attached.channel), Some(answers[0].0));
}

#[test]
fn f39_a_terminal_attached_again_says_when_its_pictures_are_missing() {
    // Its own address: what was left is remembered over all connections.
    const LEFT: &str = "left-pictures";
    let host = Host::default();
    host.viewers().alone();
    host.set_live(&[LEFT]);
    let (backend, _wire) = open(&host);
    let mut terminal = attached_to(&backend, LEFT, Role::Active);
    host.history().deliver_fixture(LEFT, PICTURE);
    until("the picture", &mut [&mut terminal], |all| {
        all[0].shown.len() == 1 && painted(all[0])
    });
    assert!(!terminal.lacks_pictures());
    drop(terminal);
    // The peer paints the same text, without the picture.
    let mut again = attached_to(&backend, LEFT, Role::Active);
    until("the first paint", &mut [&mut again], |all| painted(all[0]));
    assert!(again.lacks_pictures());
    assert!(!again.lacks_pictures(), "said twice");
    drop(again);
    // Nothing was shown since, so nothing is missing the next time.
    let mut third = attached_to(&backend, LEFT, Role::Active);
    until("the first paint", &mut [&mut third], |all| painted(all[0]));
    assert!(!third.lacks_pictures());
}

#[test]
fn f39_a_synchronized_update_that_never_ends_is_shown_after_its_bound() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, _wire) = open(&host);
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    host.history().deliver_fixture("t1", b"\x1b[?2026hHELD");
    until("the output", &mut [&mut terminal], |all| {
        row(all[0], "HELD")
    });
    let since = Instant::now();
    loop {
        let updates = terminal
            .next(Duration::from_millis(500))
            .unwrap_or_else(|e| panic!("next: {e}"));
        if !updates.is_empty() {
            break;
        }
        assert!(since.elapsed() < Duration::from_secs(20));
    }
    assert!(!terminal.board.held());
}

#[test]
fn f39_the_first_paint_ends_when_it_is_quiet_or_after_its_bound() {
    let start = Instant::now();
    let at = |millis: u64| start + Duration::from_millis(millis);
    let waiting = Paint::waiting(false);
    assert!(matches!(
        waiting.after(false, at(9000)),
        Paint::Waiting { .. }
    ));
    let coming = waiting.after(true, at(0));
    assert!(matches!(coming.after(false, at(249)), Paint::Coming { .. }));
    assert!(matches!(coming.after(false, at(250)), Paint::Done));
    let later = coming.after(true, at(200));
    assert!(matches!(later.after(false, at(400)), Paint::Coming { .. }));
    assert!(matches!(later.after(true, at(9_999)), Paint::Coming { .. }));
    assert!(matches!(later.after(true, at(10_000)), Paint::Done));
}

/// What the updates of one read draw last, as text.
fn drawn(updates: &[SurfaceUpdate]) -> String {
    let mut text = String::new();
    for update in updates {
        match update {
            SurfaceUpdate::Frame(frame) => {
                text.extend(frame.cells.iter().map(|cell| cell.symbol.as_str()));
            }
            SurfaceUpdate::Rows { rows, .. } => {
                let cells = rows.iter().flat_map(|row| &row.cells);
                text.extend(cells.map(|cell| cell.symbol.as_str()));
            }
            _ => {}
        }
    }
    text
}

/// A program that draws in synchronized updates without a pause: each read
/// ends in the middle of one. The whole ones before it are shown at once, as
/// the pinned terminal shows them, and never the half.
#[test]
fn f39_a_whole_update_is_shown_though_the_next_has_begun() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, _wire) = open(&host);
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    host.history()
        .deliver_fixture("t1", b"\x1b[?2026h\x1b[HFRAME 0 HALF");
    let mut seen = Vec::new();
    let mut idle = Duration::ZERO;
    for number in 0..40 {
        let next = number + 1;
        let output =
            format!("\x1b[HFRAME {number} WHOLE\x1b[?2026l\x1b[?2026h\x1b[HFRAME {next} HALF ");
        host.history().deliver_fixture("t1", output.as_bytes());
        let since = Instant::now();
        loop {
            let updates = terminal
                .next(Duration::from_millis(5))
                .unwrap_or_else(|e| panic!("next: {e}"));
            let text = drawn(&updates);
            if text.contains("FRAME") {
                seen.push(text);
                break;
            }
            assert!(since.elapsed() < Duration::from_secs(20));
        }
        idle = idle.max(since.elapsed());
    }
    for (number, text) in seen.iter().enumerate() {
        assert!(
            text.contains(&format!("FRAME {number} WHOLE")),
            "{number}: {}",
            &text[..40.min(text.len())]
        );
    }
}

/// Commands that look at the whole screen leave the other terminals their
/// turn: one read stops in between and the next goes on, in order.
#[test]
fn f39_a_flood_of_commands_is_carried_out_over_several_reads() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, _wire) = open(&host);
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    let mut flood = b"\x1b_Ga=t,i=1,f=24,s=1,v=1,q=2;AAAA\x1b\\".to_vec();
    for _ in 0..6000 {
        flood.extend_from_slice(b"\x1b_Ga=p,i=1,q=2,r=3\x1b\\");
    }
    flood.extend_from_slice(b"\x1b[HAFTER THE FLOOD");
    host.history().deliver_fixture("t1", &flood);
    // All of it waits by then.
    std::thread::sleep(Duration::from_millis(500));
    let mut reads = 0;
    while !row(&terminal, "AFTER THE FLOOD") {
        let since = Instant::now();
        terminal
            .next(Duration::from_millis(5))
            .unwrap_or_else(|e| panic!("next: {e}"));
        reads += 1;
        assert!(since.elapsed() < Duration::from_secs(5));
    }
    assert!(reads > 1, "one read did it all");
}

/// The connection is gone when an answer is due: what arrived before is still
/// shown, and the loss is told after it.
#[test]
fn f39_an_answer_that_cannot_go_loses_nothing_that_was_read() {
    let host = Host::default();
    host.viewers().alone();
    let probe = crate::core_mock::paste::Probe::default();
    let (backend, _wire) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    host.history()
        .deliver_fixture("t1", b"\x1b[HLAST\x1b_Ga=q,i=1,t=f;AAAA\x1b\\ WORDS");
    std::thread::sleep(Duration::from_millis(300));
    probe
        .close
        .store(true, std::sync::atomic::Ordering::Release);
    std::thread::sleep(Duration::from_millis(500));
    let updates = terminal
        .next(Duration::ZERO)
        .unwrap_or_else(|e| panic!("lost before it was shown: {e}"));
    assert!(drawn(&updates).contains("LAST WORDS"));
    assert!(terminal.next(Duration::ZERO).is_err());
}

/// The second try of a first paint that never came: as in the pinned
/// terminal, the first attachment ends before the second is asked for.
#[test]
fn f39_a_second_attach_ends_the_first_one_before() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, _wire) = open(&host);
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    let channel = host.viewers().attaches()[0].channel;
    let silence = Paint::Waiting {
        deadline: Instant::now(),
        retry: false,
    };
    terminal.paint = silence;
    host.faults().refuse("terminal.attach", "t1", "not now");
    assert!(matches!(
        terminal.next(Duration::ZERO),
        Err(Error::Refused { .. })
    ));
    assert!(host.viewers().detached(channel));
    assert!(matches!(terminal.next(Duration::ZERO), Err(Error::Lost)));

    host.faults().allow("terminal.attach", "t1");
    let mut terminal = attached(&backend, Role::Active);
    until("the first paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    terminal.paint = silence;
    terminal
        .next(Duration::ZERO)
        .unwrap_or_else(|e| panic!("retry: {e}"));
    let attaches = host.viewers().attaches();
    assert_eq!(attaches.last().map(|attached| attached.history), Some(0));
    // The second silence is the last, on time however long the read may wait.
    until("the second paint", &mut [&mut terminal], |all| {
        painted(all[0])
    });
    terminal.paint = Paint::Waiting {
        deadline: Instant::now() + Duration::from_millis(100),
        retry: true,
    };
    let since = Instant::now();
    assert!(matches!(
        terminal.next(Duration::from_secs(5)),
        Err(Error::FirstPaintTimeout)
    ));
    assert!(since.elapsed() < Duration::from_secs(4));
}
