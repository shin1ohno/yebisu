//! The slot of the one read, without a window: cancellation and its end.
use super::*;

fn terminal(target: &str) -> TerminalView {
    let mut terminal = TerminalView::default();
    terminal.reconnect.target = target.to_owned();
    terminal.live.connected = true;
    terminal
}

fn reading(
    terminal: &TerminalView,
    wait: Duration,
) -> (
    Import,
    mpsc::SyncSender<Result<Colours, Error>>,
    Arc<AtomicBool>,
) {
    let (send, receive) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let import = Import {
        pending: Some(Pending {
            target: terminal.reconnect.target.clone(),
            generation: terminal.link.generation,
            host: "studio".into(),
            deadline: Instant::now() + wait,
            stop: stop.clone(),
            receive,
        }),
        ..Import::default()
    };
    (import, send, stop)
}

#[test]
fn a_changed_connection_stops_the_worker_and_frees_the_slot_when_it_ends() {
    let mut terminal = terminal("studio");
    let (mut import, send, stop) = reading(&terminal, GIVE_UP);
    assert_eq!(import.offer(&terminal), Offer::Reading);
    assert_eq!(import.poll(&terminal), (None, false));
    assert!(!stop.load(Ordering::Acquire));

    terminal.reconnect.target = "mini".into();
    assert_eq!(import.poll(&terminal), (None, true));
    assert!(
        stop.load(Ordering::Acquire),
        "the SSH worker is told to stop"
    );
    assert_eq!(import.offer(&terminal), Offer::Ending);
    // Coming back does not revive the cancelled read.
    terminal.reconnect.target = "studio".into();
    assert_eq!(import.offer(&terminal), Offer::Ending);
    let _ = send.try_send(Ok(Colours::default()));
    assert_eq!(import.poll(&terminal), (None, true));
    assert_eq!(import.offer(&terminal), Offer::Ready);
    assert_eq!(import.failure("studio"), None);
}

#[test]
fn a_silent_worker_times_out_once_and_its_late_answer_is_dropped() {
    let terminal = terminal("studio");
    let (mut import, send, stop) = reading(&terminal, Duration::ZERO);
    assert_eq!(import.poll(&terminal), (None, true));
    assert!(stop.load(Ordering::Acquire));
    assert_eq!(
        import.failure("studio"),
        Some("studio did not answer in time.")
    );
    let _ = send.try_send(Ok(Colours::default()));
    assert_eq!(import.poll(&terminal), (None, true));
    assert_eq!(import.offer(&terminal), Offer::Ready);
}

#[test]
fn a_worker_that_dies_is_a_failure_and_a_dropped_page_stops_it() {
    let terminal = terminal("studio");
    let (mut import, send, _) = reading(&terminal, GIVE_UP);
    drop(send);
    assert_eq!(import.poll(&terminal), (None, true));
    assert!(import.failure("studio").is_some());
    let (import, _send, stop) = reading(&terminal, GIVE_UP);
    drop(import);
    assert!(stop.load(Ordering::Acquire));
}
