use super::{
    super::pairing::{APPROVAL_TTL_MS, Pairings, TOKEN_TTL_MS},
    *,
};

const TOKEN: [u8; SECRET] = [9; SECRET];

fn open(now_ms: u64) -> Pairings {
    let mut pairings = Pairings::default();
    pairings.open(&TOKEN, now_ms).unwrap();
    pairings
}

fn claim(pairings: &mut Pairings, seed: u8, now_ms: u64) -> Result<Claim, Error> {
    pairings.claim(
        &encode(&TOKEN),
        claimant(seed),
        [seed; SECRET],
        [seed; 16],
        now_ms,
    )
}

#[test]
fn the_token_can_be_claimed_until_its_last_millisecond() {
    let mut pairings = open(T0);
    assert!(claim(&mut pairings, 1, T0 + TOKEN_TTL_MS - 1).is_ok());
    let mut pairings = open(T0);
    let late = claim(&mut pairings, 1, T0 + TOKEN_TTL_MS);
    assert_eq!(late, Err(Error::ExpiredToken));
    assert_eq!(pairings.stage(), Some(Stage::Expired));
}

#[test]
fn a_claim_can_be_approved_until_its_last_millisecond() {
    let mut pairings = open(T0);
    let code = claim(&mut pairings, 1, T0).unwrap().code;
    let accepted = pairings.accept(&code, T0 + APPROVAL_TTL_MS - 1);
    assert_eq!(accepted, Ok(claimant(1)));
    let mut pairings = open(T0);
    let code = claim(&mut pairings, 1, T0).unwrap().code;
    let accepted = pairings.accept(&code, T0 + APPROVAL_TTL_MS);
    assert_eq!(accepted, Err(Error::NotClaimed));
}

/// While the device is written to disk its phone still waits, a second yes
/// finds nothing, and neither a no nor another pairing gets in between.
#[test]
fn an_accepted_device_is_settled_exactly_once() {
    let mut pairings = open(T0);
    let first = claim(&mut pairings, 1, T0).unwrap();
    pairings.accept(&first.code, T0).unwrap();
    assert_eq!(pairings.stage(), None);
    assert_eq!(pairings.claim_state(&first.claim), Ok(ClaimState::Waiting));
    assert_eq!(pairings.accept(&first.code, T0), Err(Error::NotClaimed));
    assert_eq!(claim(&mut pairings, 2, T0), Err(Error::AlreadyClaimed));
    assert!(pairings.open(&[8; SECRET], T0).is_err());
    pairings.close();
    pairings.settle(Some(DEVICE));
    let approved = ClaimState::Approved(DEVICE);
    assert_eq!(pairings.claim_state(&first.claim), Ok(approved));
    pairings.settle(None);
    pairings.close();
    assert_eq!(pairings.claim_state(&first.claim), Ok(approved));
}

#[test]
fn the_digits_change_with_every_key_and_the_nonce() {
    let base = claimant(1);
    let mut others = vec![base.clone(), base.clone(), base.clone(), base.clone()];
    others[0].keys.everyday = public(&key(20));
    others[1].keys.presence = Some(public(&key(20)));
    others[2].keys.presence = None;
    others[3].seal = public(&key(20));
    let code = |claimant: Claimant, nonce| {
        let mut pairings = open(T0);
        pairings
            .claim(&encode(&TOKEN), claimant, nonce, [1; 16], T0)
            .unwrap()
            .code
    };
    let first = code(base.clone(), [1; SECRET]);
    assert_eq!(first.len(), 6);
    assert_ne!(first, code(base, [2; SECRET]));
    for other in others {
        assert_ne!(first, code(other, [1; SECRET]));
    }
}

#[test]
fn only_the_last_ends_are_remembered() {
    let mut pairings = Pairings::default();
    let mut claims = Vec::new();
    for seed in 1..=9 {
        pairings.open(&TOKEN, T0).unwrap();
        claims.push(claim(&mut pairings, seed, T0).unwrap().claim);
        pairings.close();
    }
    let first = pairings.claim_state(&claims[0]);
    assert_eq!(first, Err(Error::UnknownClaim));
    for claim in &claims[1..] {
        assert_eq!(pairings.claim_state(claim), Ok(ClaimState::Denied));
    }
}
