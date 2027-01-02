use super::*;

const FEW: Allowance = Allowance {
    at_once: 3,
    per_hour: 2,
};

#[test]
fn what_was_not_used_is_kept_up_to_the_whole() {
    let start = 1_000_000;
    let mut budget = Budget::new(FEW, start);
    assert!(!budget.take(4, start), "never more than there is");
    assert!(budget.take(3, start));
    assert!(!budget.take(1, start + HOUR_MS / 2 - 1));
    assert!(budget.take(1, start + HOUR_MS / 2));
    assert!(!budget.take(4, start + HOUR_MS * 1_000));
    assert!(budget.take(3, start + HOUR_MS * 1_000));
}

#[test]
fn a_clock_that_jumps_gives_no_more_than_the_whole() {
    let mut budget = Budget::new(FEW, 5_000_000);
    assert!(budget.take(3, 5_000_000));
    assert!(!budget.take(1, 0));
    assert!(!budget.take(1, 1_000));
    assert!(budget.take(3, u64::MAX));
    assert!(!budget.take(1, u64::MAX));
}
