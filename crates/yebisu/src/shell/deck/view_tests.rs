//! How a window is divided.
use super::Class;

#[test]
fn the_decision_stands_beside_only_where_there_is_room() {
    for (width, height, want) in [
        (1210., 834., Class::Wide),
        (1133., 744., Class::Wide),
        (1133., 500., Class::Stacked),
        (834., 1210., Class::Stacked),
        (560., 1000., Class::Stacked),
        (507., 1366., Class::Narrow),
        (320., 1024., Class::Narrow),
    ] {
        assert_eq!(Class::of(width, height), want, "{width} x {height}");
    }
}
