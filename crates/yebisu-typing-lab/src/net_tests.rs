use super::*;

fn profile(name: &str) -> Profile {
    Profile::parse(name).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn a_clean_link_adds_half_the_round_trip() {
    let mut link = Link::down(&profile("rtt100"), "s");
    assert_eq!(
        [0, 7, 1000].map(|t| link.deliver(t)),
        [50_000, 50_007, 51_000]
    );
}

#[test]
fn arrivals_keep_their_order_and_repeat_exactly() {
    for name in ["rtt200-lossy", "rtt100-stall@7"] {
        let run = || {
            let mut link = Link::down(&profile(name), "s");
            (0..20_000_u64)
                .map(|i| link.deliver(i * 5_000))
                .collect::<Vec<_>>()
        };
        let arrivals = run();
        assert!(arrivals.is_sorted(), "{name}");
        assert!(
            arrivals
                .iter()
                .zip(0..)
                .all(|(&at, i)| at >= i * 5_000 + profile(name).one_way())
        );
        assert_eq!(arrivals, run());
        let other = Link::down(&profile(name), "t").deliver(0);
        assert_ne!(arrivals[0], other, "another session, other luck");
    }
}

#[test]
fn a_loss_holds_back_what_follows() {
    let mut link = Link::down(&profile("rtt100-lossy"), "s");
    let arrivals: Vec<u64> = (0..5_000).map(|i| link.deliver(i * 1_000)).collect();
    let late = arrivals
        .iter()
        .zip(0..)
        .map(|(&at, i): (&u64, u64)| at - i * 1_000)
        .collect::<Vec<_>>();
    assert!(late.iter().any(|&late| late > 300_000), "a lost packet");
    let together = arrivals
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .count();
    assert!(together > 100, "{together} arrived with the one before");
}

#[test]
fn a_stall_delivers_everything_at_its_end() {
    let mut link = Link::down(&profile("rtt50-stall"), "s");
    let arrivals: Vec<u64> = (0..40_000).map(|i| link.deliver(i * 1_000)).collect();
    let longest = arrivals
        .chunk_by(|a, b| a == b)
        .map(<[u64]>::len)
        .max()
        .unwrap_or(0);
    assert!((900..3_100).contains(&longest), "{longest} ms");
}

#[test]
fn names_are_checked() {
    for bad in ["", "50", "rtt", "rtt50-wet", "rtt50@x"] {
        assert!(Profile::parse(bad).is_err(), "{bad}");
    }
    assert_eq!(Profile::list("all").map(|all| all.len()).ok(), Some(12));
    assert!(App::parse("fast").is_err());
    let old = App::parse("old").unwrap_or_else(|error| panic!("{error}"));
    let mut random = Random::new(1);
    let mean = (0..10_000)
        .map(|_| old.key.sample(&mut random))
        .sum::<u64>()
        / 10_000;
    assert!((8_800..9_200).contains(&mean), "{mean}");
    let fixed = App::parse("1.5,2,0").unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        (fixed.key.fixed, fixed.frame.fixed, fixed.draw),
        (1_500, 2_000, 0)
    );
}
