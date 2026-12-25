//! What the person is told, and when the link tries again.

use std::time::{Duration, Instant};

use yebisu_scene_client::{Fault, Status, Timing};

#[test]
fn waits_double_up_to_the_longest() {
    let timing = Timing::default();
    let waits =
        [1, 2, 3, 4, 5, 6, 7, 100, u32::MAX].map(|failed| timing.wait_after(failed).as_secs());
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30, 30]);
}

#[test]
fn every_state_is_one_plain_sentence() {
    let now = Instant::now();
    let waiting = Status::Waiting {
        fault: Fault::Silent,
        failed: 2,
        until: now + Duration::from_millis(3200),
    };
    assert_eq!(
        waiting.to_string(),
        "The host does not answer. Trying again."
    );
    assert_eq!(waiting.seconds(now), Some(4));
    assert_eq!(waiting.seconds(now + Duration::from_secs(9)), Some(0));
    assert_eq!(Status::Online.seconds(now), None);
    let missing = Status::Failed(Fault::NotInstalled);
    assert_eq!(
        missing.to_string(),
        "yebisu-modhost is not installed on this host."
    );
    let own = Fault::Other {
        text: "The disk of the host is full.",
        retry: false,
    };
    assert_eq!(own.to_string(), "The disk of the host is full.");
    assert!(!own.retries());
    // Whoever has to act is not asked again and again by the network.
    for fault in [
        Fault::Untrusted,
        Fault::Refused,
        Fault::NotInstalled,
        Fault::Version,
        Fault::Dismissed,
    ] {
        assert!(!fault.retries(), "{fault}");
    }
    for fault in [
        Fault::Unreachable,
        Fault::Closed,
        Fault::Lost,
        Fault::Silent,
        Fault::Stuck,
        Fault::Broken,
    ] {
        assert!(fault.retries(), "{fault}");
    }
    assert!(Status::Stalled { since: now }.is_connected());
    assert!(!waiting.is_connected() && !Status::Paused.is_connected());
}
