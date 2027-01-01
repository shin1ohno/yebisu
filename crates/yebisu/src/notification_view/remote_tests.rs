use super::*;
use crate::notifications::Sound;

const NOON: u16 = 12 * 60;

fn done() -> Source {
    Source::BuiltIn(Sound::Done)
}

#[test]
fn a_host_makes_only_so_much_noise() {
    let mut state = State::default();
    let start = Instant::now();
    let mut played = 0;
    for second in 0..60 {
        let now = start + Duration::from_secs(second);
        // Busy is the worker's word for one sound that waits already, as well.
        let was = state.remote.sounds.len();
        let _result = state.play_for_host(done(), NOON, now);
        played += state.remote.sounds.len() - was;
    }
    assert_eq!(played, MAX_SOUNDS);
    let later = start + Duration::from_secs(61);
    assert!(state.remote.may_sound(later), "the first is a minute old");
}

#[test]
fn the_persons_settings_come_first() {
    let now = Instant::now();
    let mut state = State::default();
    state.policy.sound = false;
    assert_eq!(
        state.play_for_host(done(), NOON, now),
        Err(Failure::Disabled)
    );
    state.policy.sound = true;
    state.policy.quiet = Some((NOON, NOON + 1));
    assert_eq!(
        state.play_for_host(done(), NOON, now),
        Err(Failure::QuietHours)
    );
    state.policy.muted = true;
    assert_eq!(state.play_for_host(done(), 0, now), Err(Failure::Muted));
    state.policy = Default::default();
    state.active = false;
    assert_eq!(
        state.play_for_host(done(), NOON, now),
        Err(Failure::Inactive)
    );
    assert!(state.remote.sounds.is_empty());
    // Nothing is posted unless the person wants notifications of iPadOS.
    state.post_for_host("a host", "words", "t".into());
    assert!(state.remote.posted.is_empty());
}

#[test]
fn a_later_notification_takes_the_place_of_one_with_its_tag() {
    let mut state = State::default();
    state.policy.route = Route::System;
    for tag in ["a", "b", "a", "", ""] {
        state.post_for_host("a host", "words", tag.into());
    }
    let tags: Vec<&str> = state
        .remote
        .posted
        .iter()
        .map(|(_, tag)| tag.as_str())
        .collect();
    assert_eq!(tags, ["b", "a", "", ""]);
    for _ in 0..50 {
        state.post_for_host("a host", "words", String::new());
    }
    assert_eq!(state.remote.posted.len(), MAX_POSTED);
    state.end_posted("");
    assert_eq!(state.remote.posted.len(), MAX_POSTED, "no tag is no name");
    state.show_badge(3);
    state.forget_host();
    assert!(state.remote.posted.is_empty() && state.remote.badge == 0);
}

#[test]
fn words_are_cut_between_letters() {
    assert_eq!(cut("日本", 4), "日");
    assert_eq!(cut("ab", 4), "ab");
    assert_eq!(cut("日", 2), "");
}

/// One file that ends the worker does not end the sounds of yebisu itself.
#[test]
fn a_worker_that_ended_is_replaced() -> Result<(), Failure> {
    let mut state = State::default();
    let bad = Arc::new(|| std::panic::panic_any("a decoder gives up"));
    state.sounds()?.submit(done(), 50, bad)?;
    let end = Instant::now() + Duration::from_secs(10);
    let is_over = |state: &State| {
        state
            .sound
            .as_ref()
            .is_some_and(|service| service.is_over())
    };
    while !is_over(&state) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(is_over(&state));
    assert!(!state.sounds()?.is_over());
    state.sounds()?.submit(done(), 50, Arc::new(|| true))
}
