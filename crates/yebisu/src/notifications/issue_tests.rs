//! Reports about the attention sounds and repeated events (docs/parity).
use super::{
    Chimes, Event, Failure, HerdrKind, Inbox, Kind, Sound,
    sound::Service,
    tests::{ready, valid_event},
};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Longer than any submission may take, shorter than a person would wait.
const CLIP: Duration = Duration::from_millis(1_600);

fn started(result: Result<Service, Failure>) -> Service {
    result.unwrap_or_else(|error| panic!("service: {error:?}"))
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A burst never opens a second audio output, and leaves none open.
#[test]
fn issue_1278_a_burst_of_sounds_uses_one_output_at_a_time() {
    let open = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let played = Arc::new(AtomicUsize::new(0));
    let (release, released) = mpsc::channel::<()>();
    let (now_open, highest, count) = (open.clone(), most.clone(), played.clone());
    let service = started(Service::with_player(Box::new(move |_, _, _| {
        highest.fetch_max(
            now_open.fetch_add(1, Ordering::SeqCst) + 1,
            Ordering::SeqCst,
        );
        let _ = released.recv_timeout(Duration::from_secs(10));
        now_open.fetch_sub(1, Ordering::SeqCst);
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })));
    let submit = || service.submit(Sound::Done, 50, Arc::new(|| true));
    assert_eq!(submit(), Ok(()));
    wait_for("the first sound plays", || open.load(Ordering::SeqCst) == 1);
    let answers = (1..20).map(|_| submit()).collect::<Vec<_>>();
    assert_eq!(answers[0], Ok(()), "one sound waits");
    assert!(answers[1..].iter().all(|a| *a == Err(Failure::Busy)));
    drop(release);
    wait_for("both sounds end", || played.load(Ordering::SeqCst) == 2);
    assert_eq!(most.load(Ordering::SeqCst), 1);
    assert_eq!(open.load(Ordering::SeqCst), 0);
}

/// Playing a clip holds nothing on the caller's thread.
#[test]
fn issue_879_a_playing_sound_never_holds_up_the_app() {
    let (played, player) = mpsc::channel();
    let service = started(Service::with_player(Box::new(move |_, _, _| {
        let _ = played.send(std::thread::current().name().map(str::to_owned));
        std::thread::sleep(CLIP);
        Ok(())
    })));
    let start = Instant::now();
    let answers = [Sound::Done, Sound::Request, Sound::Done, Sound::Done]
        .map(|sound| service.submit(sound, 50, Arc::new(|| true)));
    let result = service.result();
    let took = start.elapsed();
    assert!(took < CLIP / 2, "{took:?}");
    assert_eq!(answers[0], Ok(()));
    assert_eq!(answers[3], Err(Failure::Busy), "a full queue refuses");
    assert_eq!(result, None, "nothing has ended yet");
    assert_eq!(
        player.recv_timeout(Duration::from_secs(10)),
        Ok(Some("yebisu-notification-sound".to_owned()))
    );
}

/// The Volume setting reaches the player for both sounds, and 0 plays none.
#[test]
fn issue_852_the_volume_setting_reaches_both_sounds() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let record = heard.clone();
    let service = started(Service::with_player(Box::new(move |sound, gain, _| {
        let mut heard = record.lock().unwrap_or_else(PoisonError::into_inner);
        heard.push((sound, gain));
        Ok(())
    })));
    let heard = || heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for (index, sound) in [Sound::Done, Sound::Request].into_iter().enumerate() {
        assert_eq!(service.submit(sound, 25, Arc::new(|| true)), Ok(()));
        wait_for("the sound plays", || heard().len() == index + 1);
    }
    assert_eq!(
        service.submit(Sound::Done, 0, Arc::new(|| true)),
        Err(Failure::Muted)
    );
    // The worker answers in order: this one would come after a silent one.
    assert_eq!(service.submit(Sound::Done, 100, Arc::new(|| true)), Ok(()));
    wait_for("the last sound plays", || heard().len() >= 3);
    assert_eq!(
        heard(),
        [
            (Sound::Done, 0.0625),
            (Sound::Request, 0.0625),
            (Sound::Done, 1.)
        ]
    );
}

/// An agent that asks again and again chimes once in half a minute; another
/// agent's chime and every event stay.
#[test]
fn review_7773661454_a_repeating_event_chimes_once() {
    let live = ready();
    let start = Instant::now();
    let mut inbox = Inbox::default();
    let mut played = Chimes::default();
    let mut push = |pane: &str, kind, after: u64| {
        let at = start + Duration::from_secs(after);
        let event = Event::capture(&live, valid_event(&live), at)
            .unwrap_or_else(|error| panic!("capture: {error:?}"));
        let event = Event {
            pane: Some(pane.to_owned()),
            kind,
            ..event
        };
        inbox.push(Ok(event), at);
        let last = inbox.pending.back();
        let last = last.unwrap_or_else(|| panic!("the event is gone"));
        assert_eq!(last.received, at, "every event stays");
        assert!(last.sound.is_some(), "the reader decides nothing");
        // Another connection to the same daemon is no reason to chime.
        let target = last.context("host".into(), HerdrKind::Herdr1, after);
        let chimed = !played.played_lately(&target, kind, at);
        if chimed {
            played.note(&target, kind, at);
        }
        chimed
    };
    let mut chimes = Vec::new();
    for turn in 0..10 {
        chimes.push(push("w1:p1", Kind::NeedsAttention, turn * 3));
        if turn == 1 {
            assert!(push("w1:p2", Kind::NeedsAttention, 4), "another agent");
            assert!(push("w1:p1", Kind::Finished, 5), "other news");
        }
    }
    assert!(chimes[0]);
    assert!(chimes[1..].iter().all(|chimed| !chimed), "{chimes:?}");
    assert!(push("w1:p1", Kind::NeedsAttention, 31), "much later");
    assert_eq!(inbox.pending.len(), 13);
    let pane = inbox.pending.back().map(|event| {
        let other = event.context("other".into(), HerdrKind::Herdr1, 1);
        played.played_lately(&other, event.kind, event.received)
    });
    assert_eq!(pane, Some(false), "another host's pane of the same name");
}
