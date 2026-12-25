//! A session looked at only when it asks to be: at its next deadline, and
//! after what gives it work. The stream's worker sleeps in between, so a
//! clock that is missing from `Session::next_deadline` runs late there, and
//! one that a look does not move makes it spin. Time is simulated.

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::time::Duration;

use fake_server::Link;
use streams::{Random, TestResult};
use yebisu_et::Error;
use yebisu_et::session::{OUTPUT_LIMIT, Status, Timing};

const MOMENT: Duration = Duration::from_millis(1);

#[test]
fn an_idle_connection_is_kept_by_its_deadlines_alone() -> TestResult {
    let mut link = Link::started()?;
    let looks = link.sleep(Duration::from_secs(60), false)?;
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), 0);
    // One KEEP_ALIVE per interval, and nothing in between.
    assert_eq!(link.server.keep_alives, 12);
    assert_eq!(looks, 12);
    Ok(())
}

#[test]
fn an_unanswered_keep_alive_is_noticed_at_its_deadline() -> TestResult {
    let mut link = Link::started()?;
    let start = link.now;
    link.sleep(Timing::default().keep_alive * 2 - MOMENT, true)?;
    assert_eq!(link.session.losses(), 0);
    link.sleep(MOMENT, true)?;
    assert_eq!(link.session.losses(), 1);
    assert_eq!(link.now - start, Timing::default().keep_alive * 2);
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::KeepAliveMissed)
    ));
    Ok(())
}

/// The probe of `check_now()` has a deadline of its own, before the clock's.
#[test]
fn an_unanswered_probe_is_noticed_at_its_deadline() -> TestResult {
    let mut link = Link::started()?;
    link.session.probe();
    link.turn(true)?;
    link.sleep(Timing::default().check - MOMENT, true)?;
    assert_eq!(link.session.losses(), 0);
    link.sleep(MOMENT, true)?;
    assert_eq!(link.session.losses(), 1);
    Ok(())
}

#[test]
fn a_silent_handshake_times_out_at_its_deadline() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    link.dial()?;
    link.sleep(Timing::default().handshake - MOMENT, true)?;
    assert_eq!(link.session.losses(), 1);
    link.sleep(MOMENT, true)?;
    assert_eq!(link.session.losses(), 2);
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::HandshakeTimeout)
    ));
    Ok(())
}

/// The reader holds a full output for almost a handshake's time, during
/// which nobody looks at the clocks, and drains it just before the deadline
/// they last had. etserver was not given that time, so it gets all of it now.
#[test]
fn a_reader_that_drains_just_before_a_stale_deadline_keeps_the_link() -> TestResult {
    let mut link = Link::started()?;
    link.cut();
    link.reading = false;
    // The last entry of the catchup fills the output exactly, so what is
    // still to come is the packet that confirms the connection, unread.
    let chunk = vec![b'd'; 64 * 1024];
    for _ in 0..OUTPUT_LIMIT / chunk.len() {
        link.server.send_stdout(&chunk)?;
    }
    link.dial()?;
    link.pump();
    assert!(!link.session.wants_bytes());
    assert_eq!(link.session.status(), Status::Unconfirmed);
    let stale = link.session.next_deadline().ok_or("no deadline")?;
    link.now = stale - MOMENT;
    let mut buf = vec![0_u8; 64 * 1024];
    assert_eq!(link.session.read_output(&mut buf), buf.len());
    assert!(link.session.drained(), "the worker is not told to go on");
    link.session.poll(link.now);
    assert!(!link.session.drained());
    // The confirming packet takes a while to come.
    link.now = stale + Duration::from_secs(1);
    link.session.poll(link.now);
    assert_eq!(link.session.losses(), 1, "{:?}", link.session.last_loss());
    link.reading = true;
    link.pump();
    assert_eq!(link.session.status(), Status::Connected);
    assert_eq!(link.session.losses(), 1);
    assert_eq!(link.output.len() + buf.len(), OUTPUT_LIMIT);
    Ok(())
}

/// What a random life went through.
#[derive(Default)]
struct Life {
    losses: u64,
    filled: bool,
}

/// One random life of a link: input and output of all sizes, cuts, silent
/// spells, a reader that stops, probes. What the worker would do in each
/// case follows at once; everything else is left to the deadlines.
fn random_life(seed: u64) -> Result<Life, Box<dyn std::error::Error>> {
    let mut random = Random::new(seed);
    let mut link = Link::started()?;
    let (mut sent_out, mut sent_in) = (Vec::new(), Vec::new());
    let mut silent = false;
    let mut life = Life::default();
    // Some lives have a burst that fills the output, whose reader stopped.
    let burst_at = if seed.is_multiple_of(8) { 60 } else { u64::MAX };
    for step in 0..120 {
        match random.below(12) {
            0..=2 => {
                let line = format!("in {step}\n")
                    .into_bytes()
                    .repeat(random.length(40));
                let count = link.session.write_input(&line);
                sent_in.extend_from_slice(line.get(..count).unwrap_or_default());
            }
            3..=5 => {
                let line = format!("out {step}\n")
                    .into_bytes()
                    .repeat(random.length(400));
                link.server.send_stdout(&line)?;
                sent_out.extend_from_slice(&line);
            }
            6 => link.cut(),
            7 => silent = !silent,
            8 => link.reading = !link.reading,
            9 => link.session.probe(),
            _ => {
                link.sleep(random.millis(9_000), silent)?;
            }
        }
        if step == burst_at {
            link.reading = false;
            let chunk = vec![b'b'; 64 * 1024];
            for _ in 0..70 {
                link.server.send_stdout(&chunk)?;
                sent_out.extend_from_slice(&chunk);
            }
        }
        link.turn(silent)?;
        life.filled |= link.session.output_len() >= OUTPUT_LIMIT;
    }
    life.losses = link.session.losses();
    link.reading = true;
    link.turn(false)?;
    link.sleep(Duration::from_secs(40), false)?;
    assert_eq!(link.session.status(), Status::Connected, "seed {seed}");
    assert!(link.output == sent_out, "seed {seed}: the output differs");
    assert!(
        link.server.input == sent_in,
        "seed {seed}: the input differs"
    );
    Ok(life)
}

#[test]
fn random_lives_lose_and_repeat_nothing() -> TestResult {
    let mut losses = 0;
    let mut filled = 0;
    for seed in 0..24 {
        let life = random_life(seed).map_err(|error| format!("seed {seed}: {error}"))?;
        losses += life.losses;
        filled += usize::from(life.filled);
    }
    println!("{losses} connections lost, {filled} lives with a full output");
    // The seeds are fixed, so these say that the lives were not quiet ones.
    assert!(losses > 100);
    assert!(filled >= 2);
    Ok(())
}
