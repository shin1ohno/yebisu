use super::*;

const MS: Duration = Duration::from_millis(1);

#[test]
fn percentiles_round_up_to_a_quarter_millisecond_and_never_pass_the_longest() {
    let mut latency = Latency::default();
    assert_eq!(latency.percentile(50), None);
    for ms in 1..=100 {
        latency.record(ms * MS - Duration::from_micros(100));
    }
    assert_eq!(latency.count(), 100);
    assert_eq!(latency.percentile(50), Some(50 * MS));
    assert_eq!(latency.percentile(95), Some(95 * MS));
    assert_eq!(latency.max(), 100 * MS - Duration::from_micros(100));
    assert_eq!(latency.percentile(100), Some(latency.max()));
}

#[test]
fn a_time_longer_than_every_bucket_is_told_as_the_longest() {
    let mut latency = Latency::default();
    latency.record(MS);
    latency.record(700 * MS);
    latency.record(900 * MS);
    assert_eq!(latency.percentile(95), Some(900 * MS));
}
