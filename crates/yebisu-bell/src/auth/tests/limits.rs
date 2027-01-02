use super::super::limits::RateLimiter;
use super::T0;

#[test]
fn a_bucket_spends_its_burst_and_refills_one_per_interval() {
    let mut limiter = RateLimiter::new(2, 1_000, 16);
    assert_eq!(limiter.allow("a", T0), Ok(()));
    assert_eq!(limiter.allow("a", T0), Ok(()));
    assert_eq!(limiter.allow("a", T0), Err(1_000));
    assert_eq!(limiter.allow("a", T0 + 999), Err(1));
    assert_eq!(limiter.allow("a", T0 + 1_000), Ok(()));
    assert_eq!(limiter.allow("a", T0 + 1_000), Err(1_000));
    // A long rest refills to capacity, not beyond.
    assert_eq!(limiter.allow("a", T0 + 100_000), Ok(()));
    assert_eq!(limiter.allow("a", T0 + 100_000), Ok(()));
    assert!(limiter.allow("a", T0 + 100_000).is_err());
}

#[test]
fn partial_intervals_carry_over() {
    let mut limiter = RateLimiter::new(1, 1_000, 16);
    assert!(limiter.allow("a", T0).is_ok());
    assert!(limiter.allow("a", T0 + 600).is_err());
    assert!(limiter.allow("a", T0 + 1_000).is_ok());
    assert!(limiter.allow("a", T0 + 1_500).is_err());
    assert!(limiter.allow("a", T0 + 2_000).is_ok());
}

#[test]
fn keys_have_their_own_buckets() {
    let mut limiter = RateLimiter::new(1, 1_000, 16);
    assert!(limiter.allow("a", T0).is_ok());
    assert!(limiter.allow("a", T0).is_err());
    assert!(limiter.allow("b", T0).is_ok());
}

#[test]
fn the_least_recently_used_key_is_evicted_at_capacity() {
    let mut limiter = RateLimiter::new(1, 60_000, 2);
    assert!(limiter.allow("a", T0).is_ok());
    assert!(limiter.allow("b", T0 + 1).is_ok());
    assert!(limiter.allow("c", T0 + 2).is_ok());
    assert_eq!(limiter.len(), 2);
    // "b" is still remembered and empty; "a" was forgotten.
    assert!(limiter.allow("b", T0 + 3).is_err());
    assert_eq!(limiter.len(), 2);
}

#[test]
fn a_refilled_bucket_is_evicted_before_an_older_spent_one() {
    let mut limiter = RateLimiter::new(3, 1_000, 2);
    assert!(limiter.allow("old", T0).is_ok());
    assert!(limiter.allow("old", T0).is_ok());
    assert!(limiter.allow("new", T0 + 500).is_ok());
    // At 1600 "new" is full again while "old" still owes a request.
    assert!(limiter.allow("third", T0 + 1_600).is_ok());
    assert_eq!(limiter.len(), 2);
    assert!(limiter.allow("old", T0 + 1_600).is_ok());
    assert!(limiter.allow("old", T0 + 1_600).is_ok());
    assert!(limiter.allow("old", T0 + 1_600).is_err());
}
