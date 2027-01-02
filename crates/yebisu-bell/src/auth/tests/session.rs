use super::{
    super::session::{ELEVATION_MS, SESSION_TTL_MS},
    *,
};
use yebisu_bell_core::id::RequestId;

#[test]
fn a_ninth_challenge_ends_the_first() {
    let bench = bench();
    let challenges: Vec<Challenge> = (0..9)
        .map(|index| {
            bench.clock.0.fetch_add(1, Ordering::SeqCst);
            bench.auth.challenge(client(index), &DEVICE).unwrap()
        })
        .collect();
    let answer = |challenge: &Challenge| {
        let signature = signature(challenge, Purpose::SignIn, &key(1));
        bench.auth.sign_in(&challenge.challenge, &signature)
    };
    assert!(answer(&challenges[0]).is_err());
    for challenge in &challenges[1..] {
        answer(challenge).unwrap();
    }
}

#[test]
fn a_seventeenth_session_ends_the_first() {
    let bench = bench();
    let sessions: Vec<SignedIn> = (0..17)
        .map(|index| {
            bench.clock.0.fetch_add(1, Ordering::SeqCst);
            bench.sign_in(index)
        })
        .collect();
    assert_eq!(bench.auth.session(&sessions[0].token), None);
    for session in &sessions[1..] {
        assert_eq!(bench.auth.session(&session.token).unwrap().device, DEVICE);
    }
}

#[test]
fn a_session_follows_the_roster_and_the_clock() {
    let bench = bench();
    let token = bench.sign_in(1).token;
    assert!(bench.auth.session(&token).is_some());
    bench
        .clock
        .0
        .fetch_add(SESSION_TTL_MS - 1, Ordering::SeqCst);
    assert!(bench.auth.session(&token).is_some());
    bench.roster.send_replace(Arc::default());
    assert!(bench.auth.session(&token).is_none());
    bench
        .roster
        .send_replace(Arc::new(HashMap::from([(DEVICE, claimant(1).keys)])));
    bench.clock.0.fetch_add(1, Ordering::SeqCst);
    assert!(bench.auth.session(&token).is_none());
}

/// The device was revoked between its challenge and its answer.
#[test]
fn a_challenge_of_a_revoked_device_cannot_be_answered() {
    let bench = bench();
    let challenge = bench.auth.challenge(client(1), &DEVICE).unwrap();
    let signature = signature(&challenge, Purpose::SignIn, &key(1));
    bench.roster.send_replace(Arc::default());
    assert!(
        bench
            .auth
            .sign_in(&challenge.challenge, &signature)
            .is_err()
    );
}

#[test]
fn an_elevation_lasts_five_minutes_from_the_proof() {
    let bench = bench();
    let session = bench.auth.session(&bench.sign_in(1).token).unwrap();
    let elevate = |with: u8| {
        let challenge = bench.auth.challenge(client(1), &DEVICE).unwrap();
        let signature = signature(&challenge, Purpose::Elevate, &key(with));
        bench
            .auth
            .elevate(&session, &challenge.challenge, &signature)
    };
    assert!(elevate(1).is_err(), "the everyday key proves no presence");
    assert!(!bench.auth.is_elevated(&session));
    assert_eq!(elevate(101).unwrap(), T0 + ELEVATION_MS);
    bench.clock.0.fetch_add(ELEVATION_MS - 1, Ordering::SeqCst);
    assert!(bench.auth.is_elevated(&session));
    bench.clock.0.fetch_add(1, Ordering::SeqCst);
    assert!(!bench.auth.is_elevated(&session));
}

#[test]
fn inputs_are_taken_once_and_the_memory_is_bounded() {
    let bench = bench();
    let session = bench.auth.session(&bench.sign_in(1).token).unwrap();
    let request = |number: u8| RequestId::from_bytes([number; 16]);
    for number in 0..64 {
        assert!(bench.auth.first_input(&session, request(number)));
        assert!(!bench.auth.first_input(&session, request(number)));
    }
    assert!(bench.auth.first_input(&session, request(64)));
    assert!(!bench.auth.first_input(&session, request(1)));
}
